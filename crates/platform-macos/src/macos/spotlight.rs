//! The Spotlight importer of the direct-download editions (#104). ArcForge
//! carries it in `Contents/PlugIns`, where Spotlight does not look, and
//! copies it to `~/Library/Spotlight` only when the user installs it from
//! the ArcForge menu. The file work and Spotlight's tool run off the AppKit
//! thread; only the questions and reports run on it.

mod files;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use objc2_foundation::NSOperationQueue;

use self::files::{Importer, Problem, State};
use crate::{Alert, Appearance};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Task {
    Install,
    Remove,
}

static WORKING: AtomicBool = AtomicBool::new(false);

pub(super) fn available() -> bool {
    !WORKING.load(Ordering::Acquire)
}

const DISPLAY_PATH: &str = "~/Library/Spotlight/ArcForgeSpotlight.mdimporter";

fn importer() -> Option<Importer> {
    let app = crate::own_bundle()?;
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(Importer::new(&app, &home))
}

/// Ask Spotlight to index again the files of every type the importer at
/// `bundle` claims. After an install the importer reads them; after a
/// removal, none does, and their names leave the index.
fn reindex(bundle: &Path) -> bool {
    Command::new("/usr/bin/mdimport")
        .arg("-r")
        .arg(bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Replace an installed importer of another ArcForge version with this
/// one's, once per launch, so that an update of the app updates it too. A
/// removed importer stays removed.
pub(super) fn refresh() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("arcforge-spotlight".into())
            .spawn(|| {
                let Some(importer) = importer() else { return };
                if importer.state() == Ok(State::Outdated) && importer.install() == Ok(true) {
                    reindex(&importer.installed);
                }
            });
    });
}

pub(super) fn choose(task: Task, appearance: Appearance) {
    match task {
        Task::Install => show(
            appearance,
            "Let Spotlight find files inside archives?",
            "ArcForge adds its Spotlight importer to your Library. Spotlight then indexes the names of the files inside 7z, RAR, compressed TAR, XAR, RPM, Debian and other archives, so a search for a file also finds the archive that holds it.\n\nNothing is unpacked, and archives that need a password are left out. macOS indexes ZIP and TAR archives itself.",
            &["Install"],
            false,
            move |answer| {
                if answer == Some(0) {
                    work(appearance, Task::Install);
                }
            },
        ),
        Task::Remove => work(appearance, Task::Remove),
    }
}

#[derive(Clone)]
enum Reply {
    Report(&'static str, String),
    ConfirmRemoval,
}

fn prepare(task: Task) -> Result<Reply, Problem> {
    let importer = importer().ok_or(Problem::NoImporter)?;
    match task {
        Task::Install => {
            let changed = importer.install()?;
            if !changed {
                return Ok(Reply::Report(
                    "The Spotlight importer is already installed.",
                    format!("{DISPLAY_PATH} is the importer of this copy of ArcForge."),
                ));
            }
            let mut detail = "Spotlight indexes your archives in the background. It can take a while before a search finds the files inside them.".to_owned();
            if !reindex(&importer.installed) {
                detail.push_str("\n\nSpotlight didn’t start indexing your existing archives. It indexes each one when it changes.");
            }
            Ok(Reply::Report(
                "The Spotlight importer is installed.",
                detail,
            ))
        }
        Task::Remove => match importer.state()? {
            State::Missing => Ok(Reply::Report(
                "The Spotlight importer isn’t installed.",
                format!("Nothing is installed at {DISPLAY_PATH}."),
            )),
            State::Other => Err(Problem::Conflict),
            State::Current | State::Outdated => Ok(Reply::ConfirmRemoval),
        },
    }
}

fn remove() -> Result<Reply, Problem> {
    let importer = importer().ok_or(Problem::NoImporter)?;
    if !importer.remove()? {
        return Ok(Reply::Report(
            "The Spotlight importer isn’t installed.",
            format!("Nothing is installed at {DISPLAY_PATH}."),
        ));
    }
    let detail = if reindex(&importer.bundled) {
        "Spotlight is indexing your archives again without it. Until it finishes, a search can still find files inside them."
    } else {
        "Spotlight keeps the names it has indexed until each archive changes."
    };
    Ok(Reply::Report(
        "The Spotlight importer was removed.",
        detail.to_owned(),
    ))
}

fn work(appearance: Appearance, task: Task) {
    run(appearance, move || prepare(task));
}

fn run(appearance: Appearance, job: impl FnOnce() -> Result<Reply, Problem> + Send + 'static) {
    if WORKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let started = std::thread::Builder::new()
        .name("arcforge-spotlight".into())
        .spawn(move || {
            let answer = job();
            let finish = RcBlock::new(move || {
                WORKING.store(false, Ordering::Release);
                present(appearance, answer.clone());
            });
            // SAFETY: The queue copies the block. It captures only owned,
            // Send data. Only the main queue calls it and touches AppKit.
            unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&finish) };
        });
    if started.is_err() {
        WORKING.store(false, Ordering::Release);
        present(appearance, Err(Problem::Failed));
    }
}

fn present(appearance: Appearance, result: Result<Reply, Problem>) {
    let (title, detail) = match result {
        Ok(Reply::ConfirmRemoval) => {
            show(
                appearance,
                "Remove the Spotlight importer?",
                "Spotlight stops indexing the names of the files inside archives. ArcForge asks Spotlight to index your archives again without them; until that finishes, a search can still find them.",
                &["Remove"],
                true,
                move |answer| {
                    if answer == Some(0) {
                        run(appearance, remove);
                    }
                },
            );
            return;
        }
        Ok(Reply::Report(title, detail)) => (title, detail),
        Err(problem) => {
            let detail = match problem {
                Problem::NoImporter => {
                    "Open the installed ArcForge app that includes the importer, then try again."
                }
                Problem::Conflict => {
                    "ArcForge didn’t install what is there. Check it in Finder before trying again."
                }
                Problem::Failed => {
                    "Check that ~/Library/Spotlight is a folder you can change, then try again."
                }
            };
            (
                "ArcForge couldn’t change the Spotlight importer.",
                format!("{DISPLAY_PATH}\n\n{detail}"),
            )
        }
    };
    show(appearance, title, &detail, &[], false, |_| {});
}

fn show(
    appearance: Appearance,
    question: &str,
    detail: &str,
    actions: &[&str],
    removing: bool,
    answer: impl FnOnce(Option<usize>) + 'static,
) {
    let alert = Alert {
        question,
        detail,
        actions,
        appearance,
        warning: removing,
        dismiss: if actions.is_empty() { "OK" } else { "Cancel" },
        dismiss_is_default: removing || actions.is_empty(),
        destructive: removing.then_some(0),
        details: None,
        close_requested: None,
    };
    if let Err(error) = super::show_alert(None, alert, answer) {
        eprintln!("arcforge: could not show the Spotlight importer alert: {error}");
    }
}
