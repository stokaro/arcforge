"""Add timing and RSS markers only to an exported tree for a diagnostic build.

Use a git archive outside the checkout. Compare unmodified release builds for
the end-to-end results. Phase timings exclude the marker's own sampling cost.
"""

from pathlib import Path


CORE = r"""
use std::sync::atomic::{AtomicU64 as PhaseBytes, Ordering as PhaseOrder};

static CURRENT: PhaseBytes = PhaseBytes::new(0);
static WRITTEN: PhaseBytes = PhaseBytes::new(0);
static HIGH: PhaseBytes = PhaseBytes::new(0);

#[derive(Debug, Default)]
pub(crate) struct Scratch(u64);

impl Scratch {
    pub(crate) fn append(&mut self, n: usize) {
        self.0 += n as u64;
        WRITTEN.fetch_add(n as u64, PhaseOrder::Relaxed);
        let live = CURRENT.fetch_add(n as u64, PhaseOrder::Relaxed) + n as u64;
        HIGH.fetch_max(live, PhaseOrder::Relaxed);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        CURRENT.fetch_sub(self.0, PhaseOrder::Relaxed);
    }
}

#[doc(hidden)]
pub fn creation_sample(phase: &str) {
    use std::sync::Mutex;
    use std::time::Instant;

    static PREVIOUS: Mutex<Option<Instant>> = Mutex::new(None);
    let at = Instant::now();
    let mut previous = PREVIOUS.lock().unwrap();
    let ns = previous.map(|t| at.duration_since(t).as_nanos()).unwrap_or_default();
    #[cfg(target_os = "linux")]
    let (rss, high) = {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let kib = |key| status.lines().find(|line| line.starts_with(key)).unwrap()
            .split_ascii_whitespace().nth(1).unwrap().parse::<u64>().unwrap();
        (kib("VmRSS:"), kib("VmHWM:"))
    };
    #[cfg(target_os = "macos")]
    let (rss, high) = {
        let ps = std::process::Command::new("/bin/ps").args([
            "-p", &std::process::id().to_string(), "-o", "rss="
        ]).output().unwrap();
        assert!(ps.status.success());
        (std::str::from_utf8(&ps.stdout).unwrap().trim().parse::<u64>().unwrap(), 0_u64)
    };
    eprintln!("sample {phase} {ns} {rss} {high}");
    eprintln!("spill {phase} {} {} {}", CURRENT.load(PhaseOrder::Relaxed),
              HIGH.load(PhaseOrder::Relaxed), WRITTEN.load(PhaseOrder::Relaxed));
    *previous = Some(Instant::now());
}
"""

SYNC = """    let before = std::time::Instant::now();
    let outcome = match file.full_sync() {
        Err(error) if full_sync_refused(&error) => file.plain_sync(),
        result => result,
    };
    eprintln!("sync {}", before.elapsed().as_nanos());
    outcome"""

SITES = {
    "apps/arcforge-cli/src/create.rs": [
        ("start", "let planned = match plan_filtered_archive_inputs("),
        ("plan", "let sources = planned.for_format(&request.options.format);"),
        ("result", "if let (Ok(created), Some(after)) = (&created, &request.after) {"),
    ],
    "crates/core/src/archive/inputs.rs": [
        ("inventory", "planner.visit(\"\", children, None)?;", "after"),
    ],
    "crates/core/src/archive/tar/write.rs": [
        ("tar_prepared", "let staging = StagingZip::new(target)?;"),
        ("tar_written", "crate::durable::sync_all(&file)?;"),
        ("tar_synced", "sample.phase = CreatePhase::Verifying;"),
        ("tar_verified", "staged.rewind()?;"),
        ("tar_opened", "sample.phase = CreatePhase::Publishing;"),
        ("tar_published", "staging.publish(&identity)?;", "after"),
    ],
    "crates/core/src/archive/provider/create.rs": [
        ("zip_prepared", "let staging = StagingZip::new(target)?;"),
        ("zip_written", "crate::durable::sync_all(&file)?;"),
        ("zip_synced", "progress_sample.phase = CreatePhase::Verifying;"),
        ("zip_opened", "let verification_reads = verify_contents("),
        ("zip_verified", "progress_sample.phase = CreatePhase::Publishing;"),
        ("zip_published", "staging.publish(&identity)?;", "after"),
    ],
}


def add_spill(probe, after):
    path = Path("crates/core/src/archive") / probe
    source = path.read_text()
    for old, new in [
        ("struct Spill {\n", "struct Spill {\n    probe: crate::Scratch,\n"),
        ("            unchecked: 0,\n", "            probe: crate::Scratch::default(),\n            unchecked: 0,\n"),
        (after, after + "\n        self.probe.append(bytes.len());"),
    ]:
        if source.count(old) != 1:
            raise ValueError(f"{path} missing unique marker {old!r}")
        source = source.replace(old, new)
    return path, source


def annotate():
    if any((path / ".git").exists() for path in [Path.cwd(), *Path.cwd().parents]):
        raise SystemExit("Use a fresh export outside any Git checkout")
    if not Path("crates/core/src/archive/tar/write.rs").is_file():
        raise SystemExit("Run in the root of the exported ArcForge tree")
    changes = {}
    core = Path("crates/core/src/lib.rs")
    if "fn creation_sample" in core.read_text():
        raise SystemExit("Already instrumented")
    changes[core] = core.read_text() + CORE
    sync = Path("crates/core/src/durable.rs")
    original = sync.read_text()
    start = original.index("    match file.full_sync() {")
    end = original.index("\n}", start)
    changes[sync] = original[:start] + SYNC + original[end:]
    index, text = add_spill("tar/index.rs", "writer.write_all(&bytes)?;")
    changes[index] = text
    paged = Path("crates/core/src/archive/inputs/tape.rs").is_file()
    if paged:
        tape, text = add_spill("inputs/tape.rs", "self.file.write_all(bytes)?;")
        changes[tape] = text
        cli = SITES["apps/arcforge-cli/src/create.rs"]
        cli[0] = ("start", "if let CreateFormat::Tar(options) = &request.options.format")
        cli.append(("result", "    return match result {"))
        inputs = SITES["crates/core/src/archive/inputs.rs"]
        inputs[0] = ("inventory", "planner.filter = filter;\n    planner.store_links = true;\n"
                    "    planner.roots = roots(&children);\n    planner.visit(\"\", children, None)?;", "after")
        inputs.append(("scan", "planner.emit()"))
        SITES["crates/core/src/archive/tar/write.rs"].append(
            ("plan", "    let (report, ()) = write_tar("))
    for name, sites in SITES.items():
        path = Path(name)
        source = path.read_text()
        prefix = "arcforge_core" if name.startswith("apps/") else "crate"
        for label, line, *where in sites:
            needle = f"    {line}\n"
            if source.count(needle) != 1:
                raise ValueError(f"{name} needs exactly one marker site for {label}")
            marker = f'    {prefix}::creation_sample("{label}");\n'
            if label == "scan":
                marker += ('    eprintln!("streamed {} {} {}", planner.visited, '
                           'planner.items.capacity() * std::mem::size_of::<PlannedInput>(), '
                           'planner.found.len());\n')
            if label == "inventory":
                marker += ('    eprintln!("inventory {} {} {} {} {} {}", planner.items.len(), '
                           'planner.items.capacity() * std::mem::size_of::<PlannedInput>(), '
                           'planner.items.iter().map(|x| x.path.capacity()).sum::<usize>(), '
                           'planner.items.iter().filter_map(|x| x.source.as_ref()).map(|x| x.capacity()).sum::<usize>(), '
                           'planner.items.iter().filter_map(|x| x.staged()).map(|x| x.source.capacity()).sum::<usize>(), '
                           'planner.found.iter().map(|s| s.capacity()).sum::<usize>());\n')
            source = source.replace(needle, needle + marker if where else marker + needle)
        changes[path] = source
    for path, text in changes.items():
        path.write_text(text)


if __name__ == "__main__":
    annotate()
