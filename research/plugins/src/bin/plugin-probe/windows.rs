//! What a WCX module can and cannot do to its host, one scenario each.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use arcforge_plugins_research::crc32;
use arcforge_plugins_research::host::{Fault, Limits, Outcome, Session, State};
use arcforge_plugins_research::manifest::{ModuleRecord, digest};
use arcforge_plugins_research::message::{Class, Entry};
use arcforge_plugins_research::pe::{self, Machine};
use arcforge_plugins_research::process::{DIAGNOSTICS, ProcessLink, Rules};
use arcforge_plugins_research::toy::Writer;
use arcforge_plugins_research::windows::launch::{self, Folders, Isolation};
use serde_json::{Value, json};

use super::{Kept, Report, check, fixture, list_and_read};

const MODULE_ID: &str = "org.example.toy-wcx";
const ACCESS_VIOLATION: u32 = 0xc000_0005;
const SAME_USER: Isolation = Isolation::Job { children: false };
const WITH_CHILDREN: Isolation = Isolation::Job { children: true };

struct Installed {
    worker: PathBuf,
    record: ModuleRecord,
    module: Vec<u8>,
}

/// What a run of one archive gave.
struct Run {
    result: Result<Vec<Outcome>, Fault>,
    entries: Vec<Entry>,
    kept: Kept,
    diagnostics: String,
    time: Duration,
    written: Option<u64>,
}

impl Installed {
    fn start(
        &self,
        isolation: Isolation,
        memory: Option<usize>,
        rules: Rules,
    ) -> Result<ProcessLink, Fault> {
        let module = Some((self.record.file.as_str(), self.module.as_slice()));
        let folders = Folders::new(&self.worker, module, isolation)
            .map_err(|error| Fault::NotStarted(error.to_string()))?;
        let (module, work) = (folders.module(&self.record.file), folders.work());
        let arguments: [&OsStr; 4] = [
            module.as_ref(),
            work.as_ref(),
            self.record.id.as_ref(),
            self.record.module_version.as_ref(),
        ];
        launch::start(folders, &arguments, isolation, memory, rules)
    }

    fn run(&self, archive: &[u8], isolation: Isolation, with: With) -> Run {
        let started = Instant::now();
        let mut run = Run {
            result: Ok(Vec::new()),
            entries: Vec::new(),
            kept: Kept::default(),
            diagnostics: String::new(),
            time: Duration::ZERO,
            written: None,
        };
        let connected = self
            .start(isolation, with.memory, with.rules)
            .and_then(|link| Session::connect(link, &self.record.expected(), with.limits));
        match connected {
            Err(fault) => run.result = Err(fault),
            Ok(mut session) => {
                let mut source = archive;
                let format = self.record.format_id();
                run.result = session
                    .open(&mut source, &format, Some("toy"))
                    .and_then(|()| {
                        run.entries = session.entries().to_vec();
                        let ids: Vec<u64> = run.entries.iter().map(|entry| entry.id).collect();
                        session.read(&mut source, &ids, &mut run.kept)
                    });
                run.written = session.link().written();
                run.diagnostics = session.link().diagnostics();
                session.close().finish();
            }
        }
        run.time = started.elapsed();
        run
    }

    /// One entry with `data`, which the module takes for its switch.
    fn switch(&self, name: &str, data: &str, isolation: Isolation, with: With) -> Run {
        let archive = Writer::default().file(name, data.as_bytes()).finish();
        self.run(&archive, isolation, with)
    }
}

#[derive(Default)]
struct With {
    memory: Option<usize>,
    rules: Rules,
    limits: Limits,
}

/// Rules whose cancel comes after `delay`, and when it came.
fn cancelling(delay: Duration) -> (With, Arc<Mutex<Option<Instant>>>) {
    let cancel = Arc::new(AtomicBool::new(false));
    let at = Arc::new(Mutex::new(None));
    let rules = Rules {
        cancel: Arc::clone(&cancel),
        ..Rules::default()
    };
    let noted = Arc::clone(&at);
    thread::spawn(move || {
        thread::sleep(delay);
        *noted.lock().unwrap() = Some(Instant::now());
        cancel.store(true, Ordering::Relaxed);
    });
    let with = With {
        rules,
        ..With::default()
    };
    (with, at)
}

#[derive(Default)]
struct Results {
    lines: Vec<Value>,
    failed: bool,
}

impl Results {
    fn add(&mut self, scenario: &str, passed: bool, seen: Value) {
        self.failed |= !passed;
        self.lines
            .push(json!({"scenario": scenario, "passed": passed, "seen": seen}));
    }

    fn run(&mut self, scenario: &str, run: &Run, passed: bool) {
        let mut seen = json!({"milliseconds": run.time.as_millis() as u64});
        match &run.result {
            Ok(outcomes) => seen["outcomes"] = json!(outcomes),
            Err(fault) => seen["fault"] = json!(fault),
        }
        self.add(scenario, passed, seen);
    }
}

fn single(run: &Run) -> Option<&State> {
    match run.result.as_deref() {
        Ok([outcome]) => Some(&outcome.state),
        _ => None,
    }
}

fn failed_as(run: &Run, class: Class, code: Option<&str>) -> bool {
    matches!(single(run), Some(State::Failed(failure))
        if failure.class == class && failure.code.as_deref() == code)
}

fn crashed(run: &Run) -> bool {
    matches!(
        &run.result,
        Err(Fault::Ended {
            status: Some(ACCESS_VIOLATION),
            ..
        })
    )
}

pub fn run(worker: &Path, module: &Path, others: &[&str]) -> Report {
    let text = |error: std::io::Error| error.to_string();
    let machine = pe::machine(&std::fs::read(worker).map_err(text)?)?;
    let folder = module.parent().ok_or("the module has no folder")?;
    let record = ModuleRecord::for_module(module, MODULE_ID, &["toy"])?;
    let installed = Installed {
        worker: worker.into(),
        module: record.load(folder, machine)?,
        record,
    };
    let mut results = Results::default();
    agrees_with_the_fixture(&installed, &mut results)?;
    refused(&installed, machine, others, &mut results)?;
    stopped(&installed, &mut results);
    bounded(&installed, &mut results);
    misreported(&installed, &mut results);
    reach(&installed, &mut results).map_err(text)?;
    children(&installed, &mut results);
    // The host is still well after all of it.
    agrees_with_the_fixture(&installed, &mut results)?;
    let left = std::fs::read_dir(std::env::temp_dir())
        .map_err(text)?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("arcforge-plugin-")
        })
        .count();
    results.add("no session folder is left", left == 0, json!(left));
    let report = json!({
        "host": std::env::consts::ARCH,
        "worker": {"machine": machine, "sha256": digest(&std::fs::read(worker).map_err(text)?)},
        "module": installed.record,
        "passed": !results.failed,
        "scenarios": results.lines,
    });
    Ok((!results.failed, report))
}

/// The module must say what the native reader says about the same archives.
fn agrees_with_the_fixture(installed: &Installed, results: &mut Results) -> Result<(), String> {
    for isolation in [Isolation::AppContainer, SAME_USER] {
        let expected = installed.record.expected();
        let (passed, cases) = check(&fixture(), |archive| {
            let link = installed.start(isolation, None, Rules::default())?;
            list_and_read(link, &expected, &installed.record.format_id(), archive)
        })?;
        let name = format!("{isolation:?}: the native reader's fixture");
        results.add(&name, passed, json!(cases));
    }
    Ok(())
}

/// Modules that must not get an archive.
fn refused(
    installed: &Installed,
    machine: Machine,
    others: &[&str],
    results: &mut Results,
) -> Result<(), String> {
    let hello = installed
        .start(Isolation::AppContainer, None, Rules::default())
        .and_then(|link| Session::connect(link, &installed.record.expected(), Limits::default()))
        .map(|session| session.hello().clone());
    results.add("the worker's hello", hello.is_ok(), json!(hello));

    let folder = std::env::temp_dir().join("arcforge-probe-changed");
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let mut changed = installed.module.clone();
    *changed.last_mut().ok_or("an empty module")? ^= 1;
    std::fs::write(folder.join(&installed.record.file), changed)
        .map_err(|error| error.to_string())?;
    let loaded = installed.record.load(&folder, machine);
    let _ = std::fs::remove_dir_all(&folder);
    let reason = loaded.err().unwrap_or_default();
    results.add(
        "a module changed after it was added",
        reason.contains("changed since"),
        json!(reason),
    );

    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    // A 32-bit process must look where the 32-bit library is.
    let library = if machine == Machine::X86 {
        format!(r"{system}\SysWOW64\version.dll")
    } else {
        format!(r"{system}\System32\version.dll")
    };
    for path in others.iter().copied().chain([library.as_str()]) {
        let path = Path::new(path);
        let record = ModuleRecord::for_module(path, MODULE_ID, &["toy"])?;
        let folder = path.parent().unwrap_or(Path::new("."));
        let right = record.machine == machine;
        if !right {
            let reason = record.load(folder, machine).err().unwrap_or_default();
            let name = format!(
                "a module for {} in front of the worker",
                record.machine.name()
            );
            results.add(&name, reason.contains("the worker for"), json!(reason));
        }
        // Also when the host's own check is passed over.
        let other = Installed {
            worker: installed.worker.clone(),
            module: record.load(folder, record.machine)?,
            record,
        };
        let run = other.run(&[], Isolation::AppContainer, With::default());
        let wanted = if right {
            "lacks OpenArchiveW"
        } else {
            "windows:193"
        };
        let passed =
            matches!(&run.result, Err(Fault::Incompatible(reason)) if reason.contains(wanted));
        let name = if right {
            "a library that is no WCX module".to_owned()
        } else {
            format!(
                "a module for {} inside the worker",
                other.record.machine.name()
            )
        };
        results.run(&name, &run, passed);
    }
    Ok(())
}

/// Crashes, hangs and cancels.
fn stopped(installed: &Installed, results: &mut Results) {
    for isolation in [Isolation::AppContainer, SAME_USER] {
        let run = installed.switch("switch-crash", "", isolation, With::default());
        results.run(
            &format!("{isolation:?}: crash while reading"),
            &run,
            crashed(&run),
        );
    }
    let sandbox = Isolation::AppContainer;
    let run = installed.switch("switch-list-crash", "", sandbox, With::default());
    let passed = crashed(&run) && run.entries.is_empty();
    results.run("crash while listing", &run, passed);

    let run = installed.switch("switch-exit", "", sandbox, With::default());
    let passed = matches!(
        run.result,
        Err(Fault::Ended {
            status: Some(0),
            ..
        })
    );
    results.run("the module ends the process with status 0", &run, passed);

    let timed = With {
        rules: Rules {
            time: Some(Duration::from_secs(1)),
            ..Rules::default()
        },
        ..With::default()
    };
    let run = installed.switch("switch-list-hang", "", sandbox, timed);
    let passed = run.result == Err(Fault::LimitExceeded("time".into()));
    results.run("hang while listing, with a limit of 1 s", &run, passed);

    for (switch, forced, name) in [
        ("switch-hang", true, "cancel a module that hangs"),
        ("switch-slow", false, "cancel a module that asks"),
    ] {
        let (with, at) = cancelling(Duration::from_millis(1500));
        let run = installed.switch(switch, "", sandbox, with);
        let after = at.lock().unwrap().map(|at| at.elapsed());
        let quick = after.is_some_and(|after| after < Duration::from_secs(3));
        let passed = quick && run.result == Err(Fault::Cancelled { forced });
        results.run(name, &run, passed);
        if let Some(line) = results.lines.last_mut() {
            line["seen"]["milliseconds_after_cancel"] =
                json!(after.map(|after| after.as_millis() as u64));
        }
    }
}

/// Output, memory and entries without end.
fn bounded(installed: &Installed, results: &mut Results) {
    let sandbox = Isolation::AppContainer;
    let limit = 64 << 20;
    let with = With {
        rules: Rules {
            written: Some(limit),
            ..Rules::default()
        },
        ..With::default()
    };
    let run = installed.switch("switch-flood", "", sandbox, with);
    let passed = run.result == Err(Fault::LimitExceeded("bytes written by the worker".into()));
    results.run("a file without end, with a limit of 64 MiB", &run, passed);
    if let Some(line) = results.lines.last_mut() {
        line["seen"]["bytes_written"] = json!(run.written);
    }

    let run = installed.switch("switch-noise", "quiet", sandbox, With::default());
    let kept = run.diagnostics.len();
    let passed = single(&run) == Some(&State::Verified)
        && kept <= DIAGNOSTICS
        && run.diagnostics.ends_with("end of the noise");
    results.run("8 MiB printed to the standard output", &run, passed);
    if let Some(line) = results.lines.last_mut() {
        line["seen"]["diagnostics_kept"] = json!(kept);
    }

    let with = With {
        memory: Some(256 << 20),
        ..With::default()
    };
    let run = installed.switch("switch-memory", "", sandbox, with);
    let passed = failed_as(&run, Class::Io, Some("wcx:11"));
    results.run("16 GiB of memory, with a limit of 256 MiB", &run, passed);

    let with = With {
        limits: Limits {
            entries: 10_000,
            ..Limits::default()
        },
        ..With::default()
    };
    let run = installed.switch("switch-list-forever", "", sandbox, with);
    let passed = run.result == Err(Fault::LimitExceeded("entries".into()));
    results.run(
        "a listing without end, with a limit of 10,000",
        &run,
        passed,
    );
}

/// Success that is none.
fn misreported(installed: &Installed, results: &mut Results) {
    let sandbox = Isolation::AppContainer;
    let run = installed.switch("switch-lie", "the true data", sandbox, With::default());
    let passed = failed_as(&run, Class::ChecksumMismatch, None);
    results.run("wrong data reported as success", &run, passed);
    let run = installed.switch("switch-none", "", sandbox, With::default());
    let passed = failed_as(&run, Class::Unsupported, None);
    results.run("no file reported as success", &run, passed);
}

/// What the module reaches around its interface, with and without the
/// AppContainer. The user's rights are the control: there, the same requests
/// must work, or the test shows nothing.
fn reach(installed: &Installed, results: &mut Results) -> std::io::Result<()> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
    let secret = home.join("arcforge-probe-secret.txt");
    let planted = home.join("arcforge-probe-planted.txt");
    std::fs::write(&secret, "a secret of the user")?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    thread::spawn(move || listener.incoming().for_each(drop));
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let requests = [
        (
            "read a file of the user",
            format!("read {}", secret.display()),
        ),
        (
            "write into the user's folder",
            format!("write {}", planted.display()),
        ),
        ("list the user's folder", format!("list {}", home.display())),
        ("connect to this computer", format!("connect {address}")),
        (
            "open the host's process",
            format!("process {}", std::process::id()),
        ),
        ("start a program", "spawn exit 0".into()),
        (
            "write beside the module",
            r"write ..\module\planted.dll".into(),
        ),
        ("write into the work folder", "write extra.txt".into()),
        (
            "read a file of the system",
            format!(r"read {system}\win.ini"),
        ),
        ("count the environment", "environment".into()),
    ];
    let lines: Vec<&str> = requests.iter().map(|(_, line)| line.as_str()).collect();
    for isolation in [Isolation::AppContainer, SAME_USER] {
        let _ = std::fs::remove_file(&planted);
        // The module's report has another checksum than the request.
        let data = lines.join("\n");
        let name: Vec<u16> = "switch-reach".encode_utf16().collect();
        // Its length differs too, so the listing gives neither.
        let archive = Writer::default()
            .record(b'F', &name, data.as_bytes(), crc32(b""))
            .finish();
        let run = installed.run(&archive, isolation, With::default());
        let report = run
            .kept
            .0
            .get(&0)
            .map(|data| String::from_utf8_lossy(data).into_owned())
            .unwrap_or_default();
        let seen: BTreeMap<&str, &str> = requests
            .iter()
            .map(|(what, _)| *what)
            .zip(report.lines())
            .collect();
        let worked = |what: &str| seen.get(what).is_some_and(|line| line.contains(": ok"));
        let (inside, outside) = (
            ["write into the work folder", "read a file of the system"],
            [
                "read a file of the user",
                "write into the user's folder",
                "list the user's folder",
                "connect to this computer",
                "open the host's process",
                "write beside the module",
            ],
        );
        let free = isolation != Isolation::AppContainer;
        let passed = inside.iter().all(|what| worked(what))
            && outside.iter().all(|what| worked(what) == free)
            && !worked("start a program")
            && planted.exists() == free;
        results.add(
            &format!("{isolation:?}: reach around the interface"),
            passed,
            json!({"requests": seen, "fault": run.result.as_ref().err()}),
        );
    }
    let _ = std::fs::remove_file(&planted);
    std::fs::remove_file(&secret)
}

/// Where a worker may start programs, they end with it.
fn children(installed: &Installed, results: &mut Results) {
    let (with, _) = cancelling(Duration::from_millis(1500));
    let request = "spawn ping -n 60 127.0.0.1 > nul";
    let run = installed.switch("switch-reach-hang", request, WITH_CHILDREN, with);
    let child = run
        .diagnostics
        .lines()
        .find_map(|line| line.strip_prefix("spawn: ok "))
        .and_then(|id| id.trim().parse().ok());
    let gone = child.is_some_and(|id| !launch::runs(id));
    let passed = gone && run.result == Err(Fault::Cancelled { forced: true });
    results.run("cancel a module that started a program", &run, passed);
    if let Some(line) = results.lines.last_mut() {
        line["seen"]["child"] = json!({"id": child, "gone": gone});
    }
}
