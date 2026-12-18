use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal as _, Read as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use rustix::fs::OFlags;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use super::super::{MC_VERSION, require_foreground};
use super::descriptor::{private_directory, verify_mc_path};
use super::session;
use super::{Descriptor, Output, escape_display, usage_error};

const SCHEMA: &str = "arcforge.mc-host-qualification.v1";
const CALLBACK: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../integrations/midnight-commander/uarcforge"
));
const MAX_REPORT_BYTES: u64 = 1024 * 1024;
const MAX_EXECUTABLE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Deserialize)]
struct Report {
    schema: String,
    qualified: bool,
    #[serde(flatten)]
    build: Option<Build>,
}

#[derive(Deserialize)]
struct Build {
    system: String,
    architecture: String,
    mc_version: Vec<String>,
    sha256: ExecutableDigests,
    invalid_cases: BTreeMap<String, String>,
    unsafe_cases: Vec<String>,
    adapter_error: Option<String>,
    adapter_checks: Vec<String>,
}

#[derive(Deserialize)]
struct ExecutableDigests {
    host: String,
    cli: String,
    callback: String,
}

pub(in crate::midnight_commander) struct QualifiedLaunch {
    pub cli: PathBuf,
    pub host: PathBuf,
    pub report: PathBuf,
    digests: ExecutableDigests,
}

impl QualifiedLaunch {
    pub fn validate(mc: &Path, report: &Path) -> io::Result<Self> {
        let report = fs::canonicalize(report)?;
        let build = read_report(&report)?;
        let host = fs::canonicalize(mc)?;
        let cli = fs::canonicalize(std::env::current_exe()?)?;
        check_executable(&host, "Midnight Commander", &build.sha256.host)?;
        check_executable(&cli, "ArcForge CLI", &build.sha256.cli)?;
        if format!("{:x}", Sha256::digest(CALLBACK)) != build.sha256.callback {
            return Err(io::Error::other(
                "the bundled extfs callback has changed; qualify this build again",
            ));
        }
        Ok(Self {
            cli,
            host,
            report,
            digests: build.sha256,
        })
    }
}

pub(crate) fn open_view(args: &[OsString]) -> Output {
    let [descriptor, mc_flag, mc, report_flag, report] = args else {
        return usage_error("expected mc open-view DESCRIPTOR --mc PATH --qualification REPORT");
    };
    if mc_flag != "--mc" || report_flag != "--qualification" || !Path::new(mc).is_absolute() {
        return usage_error(
            "expected mc open-view DESCRIPTOR --mc ABSOLUTE-PATH --qualification REPORT",
        );
    }
    match launch(Path::new(descriptor), Path::new(mc), Path::new(report)) {
        Ok(code) => Output {
            code,
            text: String::new(),
        },
        Err(error) => Output {
            code: 1,
            text: format!("arcforge-cli: {}\n", escape_display(&error.to_string())),
        },
    }
}

fn launch(descriptor: &Path, mc: &Path, report: &Path) -> io::Result<u8> {
    let build = QualifiedLaunch::validate(mc, report)?;
    if !(io::stdin().is_terminal() && io::stdout().is_terminal() && io::stderr().is_terminal()) {
        return Err(io::Error::other(
            "opening a Midnight Commander view requires a foreground terminal",
        ));
    }
    require_foreground(io::stdin())?;
    let descriptor = std::path::absolute(descriptor)?;
    verify_mc_path(&descriptor)?;
    let (view, source) = Descriptor::load(&descriptor)?;
    view.stamp.verify(&source).map_err(io::Error::other)?;
    let mut vfs = descriptor.into_os_string();
    vfs.push("/uarcforge://");
    let session = session::start(Path::new("/tmp"))?;
    let root = session.path().canonicalize()?;
    private_directory(&root)?;
    let callback = root.join("data/mc/extfs.d/uarcforge");
    fs::create_dir_all(callback.parent().expect("callback belongs to a profile"))?;
    write_callback(&callback)?;
    fs::create_dir(root.join("bin"))?;
    fs::create_dir(root.join("tmp"))?;
    // Verify the exact private copies that will run in this session. A
    // package upgrade can replace either original while the session lives.
    let session_mc = root.join("bin/mc");
    stage_executable(
        &build.host,
        &session_mc,
        "Midnight Commander",
        &build.digests.host,
    )?;
    stage_executable(
        &build.cli,
        &root.join("bin/arcforge-cli"),
        "ArcForge CLI",
        &build.digests.cli,
    )?;
    let path = std::env::join_paths([
        root.join("bin"),
        PathBuf::from("/bin"),
        PathBuf::from("/usr/bin"),
    ])
    .map_err(io::Error::other)?;
    let signals = session::Signals::register()?;
    let host = Command::new(session_mc)
        .args([OsString::from("-u"), vfs])
        .env_clear()
        .env("HOME", &root)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("TMPDIR", root.join("tmp"))
        .env("PATH", path)
        .env("SHELL", "/bin/sh")
        .env(
            "TERM",
            std::env::var_os("TERM").unwrap_or_else(|| OsString::from("xterm-256color")),
        )
        .env(
            "LC_ALL",
            if cfg!(target_os = "macos") {
                "en_US.UTF-8"
            } else {
                "C.UTF-8"
            },
        )
        .spawn()?;
    let status = session::wait(host, &signals)?;
    drop(signals);
    drop(session);
    Ok(status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .unwrap_or(1))
}

fn stage_executable(source: &Path, target: &Path, label: &str, digest: &str) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        // Keep platform execution attributes, including quarantine, on the
        // copy alongside the byte-for-byte executable.
        let status = Command::new("/bin/cp")
            .arg("-p")
            .arg(source)
            .arg(target)
            .env_clear()
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!(
                "could not stage {label} ({status})"
            )));
        }
    }
    #[cfg(target_os = "linux")]
    fs::copy(source, target)?;
    fs::set_permissions(target, fs::Permissions::from_mode(0o500))?;
    check_executable(target, label, digest)
}

fn write_callback(path: &Path) -> io::Result<()> {
    use std::io::Write as _;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(path)?
        .write_all(CALLBACK)
}

fn read_report(path: &Path) -> io::Result<Build> {
    let mut bytes = Vec::new();
    open_regular(path)?
        .take(MAX_REPORT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_REPORT_BYTES {
        return Err(io::Error::other(
            "the Midnight Commander qualification report exceeds 1 MiB",
        ));
    }
    let report: Report = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    if report.schema != SCHEMA || !report.qualified {
        return Err(io::Error::other(
            "the report did not qualify this host; run scripts/qualify_mc_host.py",
        ));
    }
    let build = report.build.ok_or_else(|| {
        io::Error::other("the qualification report is missing the build identity")
    })?;
    if !build.invalid_cases.is_empty()
        || !build.unsafe_cases.is_empty()
        || build.adapter_error.is_some()
        || build.adapter_checks.is_empty()
    {
        return Err(io::Error::other(
            "the report includes unsuccessful compatibility checks; qualify this build again",
        ));
    }
    let (system, arch) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("Darwin", "arm64"),
        ("macos", arch) => ("Darwin", arch),
        (_, arch) => ("Linux", arch),
    };
    if build.system != system
        || build.architecture != arch
        || build.mc_version.first().map(String::as_str) != Some(MC_VERSION)
    {
        return Err(io::Error::other(
            "the qualification report targets a different platform or host version",
        ));
    }
    Ok(build)
}

fn open_regular(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(OFlags::NONBLOCK.bits() as i32)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("qualification requires regular files"));
    }
    Ok(file)
}

fn check_executable(path: &Path, label: &str, expected: &str) -> io::Result<()> {
    let file = open_regular(path)?;
    let original = file.metadata()?;
    let mut digest = Sha256::new();
    let read = io::copy(&mut file.take(MAX_EXECUTABLE_BYTES + 1), &mut digest)?;
    let current = fs::metadata(path)?;
    if read != original.len()
        || read > MAX_EXECUTABLE_BYTES
        || original.dev() != current.dev()
        || original.ino() != current.ino()
        || original.ctime() != current.ctime()
        || original.ctime_nsec() != current.ctime_nsec()
        || format!("{:x}", digest.finalize()) != expected
    {
        return Err(io::Error::other(format!(
            "{label} does not match the qualification report; qualify this executable again"
        )));
    }
    Ok(())
}
