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

use self::files::{Importer, Problem, Reviewed};
use crate::{Alert, Appearance};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Task {
    Install,
    Remove,
}

static WORKING: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub(super) fn is_installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

fn inspect_importer() {
    let installed = importer().is_some_and(|item| matches!(item.installed_copy(), Ok(Some(_))));
    INSTALLED.store(installed, Ordering::Release);
}

pub(super) fn available() -> bool {
    !WORKING.load(Ordering::Acquire)
}

const DISPLAY_PATH: &str = "~/Library/Spotlight/ArcForgeSpotlight.mdimporter";

fn importer() -> Option<Importer> {
    let app = crate::own_bundle()?;
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(Importer::new(&app, &home))
}

/// The later reindex, run by `/bin/sh` in a process of its own so that it
/// still happens when ArcForge quits, or is moved to the Trash, while it
/// waits. Spotlight loads a new importer, and lets go of a removed one, some
/// time after the file changes: about 20 seconds on macOS 15 and 26, minutes
/// on a busy Mac. An archive indexed before that is read by the removed
/// importer once more and keeps its names until it changes, or is read
/// without the new one. So it waits until `mdimport -L` lists `$1` (`$3` is
/// `yes`) or no longer does (`no`), checking every 2 seconds for at most `$4`
/// seconds, or waits all of them for anything else; then `mdimport -r $2`
/// asks Spotlight to index again the files of the types that importer
/// claims, and `$5`, when given, is deleted. `$6` is the `mdimport` to run.
const REINDEX: &str = r#"installed=$1 claims=$2 want=$3 limit=$4 cleanup=$5 mdimport=$6 waited=0
while [ "$waited" -lt "$limit" ]; do
  if "$mdimport" -L 2>&1 | /usr/bin/grep -qF "\"$installed\""; then listed=yes; else listed=no; fi
  [ "$listed" = "$want" ] && break
  /bin/sleep 2
  waited=$((waited + 2))
done
"$mdimport" -r "$claims" >/dev/null 2>&1
[ -n "$cleanup" ] && /bin/rm -rf "$cleanup"
exit 0
"#;

const MDIMPORT: &str = "/usr/bin/mdimport";

/// The longest wait for Spotlight to load or let go of the importer.
const LISTING_WAIT: u32 = 600;
/// An update keeps the importer's path, so the listing shows no change;
/// this is the time Spotlight is given to load the new copy.
const UPDATE_WAIT: u32 = 30;

/// What the reindex waits for before it asks Spotlight.
#[derive(Clone, Copy)]
enum Until {
    Listed,
    Unlisted,
    Updated,
}

impl Until {
    /// The longest wait, in seconds.
    fn limit(self) -> u32 {
        match self {
            Self::Listed | Self::Unlisted => LISTING_WAIT,
            Self::Updated => UPDATE_WAIT,
        }
    }
}

/// Start the reindex of `REINDEX`, waiting at most `limit` seconds, and
/// return without waiting for it.
fn reindex_later(
    installed: &Path,
    claims: &Path,
    until: Until,
    limit: u32,
    cleanup: Option<&Path>,
    mdimport: &Path,
) -> std::io::Result<std::process::Child> {
    use std::os::unix::process::CommandExt;
    let want = match until {
        Until::Listed => "yes",
        Until::Unlisted => "no",
        Until::Updated => "later",
    };
    Command::new("/bin/sh")
        .arg("-c")
        .arg(REINDEX)
        .arg("arcforge-spotlight-index")
        .arg(installed)
        .arg(claims)
        .arg(want)
        .arg(limit.to_string())
        .arg(cleanup.map(Path::as_os_str).unwrap_or_default())
        .arg(mdimport)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Not ended by a terminal's hangup or interrupt with ArcForge.
        .process_group(0)
        .spawn()
}

/// `reindex_later` for the app: a thread reaps the process while ArcForge
/// runs; launchd does once ArcForge has quit.
fn reindex(installed: &Path, claims: &Path, until: Until, cleanup: Option<&Path>) {
    match reindex_later(
        installed,
        claims,
        until,
        until.limit(),
        cleanup,
        Path::new(MDIMPORT),
    ) {
        Ok(mut child) => {
            let _ = std::thread::Builder::new()
                .name("arcforge-spotlight-index".into())
                .spawn(move || child.wait());
        }
        Err(error) => {
            eprintln!("arcforge: could not ask Spotlight to index archives again: {error}");
            if let Some(cleanup) = cleanup {
                let _ = std::fs::remove_dir_all(cleanup);
            }
        }
    }
}

/// Replace an installed importer of another ArcForge version with this
/// one's, once per launch, so that an update of the app updates it too. A
/// removed importer stays removed.
pub(super) fn refresh() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        WORKING.store(true, Ordering::Release);
        let started = std::thread::Builder::new()
            .name("arcforge-spotlight".into())
            .spawn(|| {
                if let Some(importer) = importer()
                    && importer.refresh() == Ok(true)
                {
                    reindex(
                        &importer.installed,
                        &importer.installed,
                        Until::Updated,
                        None,
                    );
                }
                inspect_importer();
                WORKING.store(false, Ordering::Release);
            });
        if started.is_err() {
            WORKING.store(false, Ordering::Release);
        }
    });
}

pub(super) fn choose(task: Task, appearance: Appearance) {
    match task {
        Task::Install => show(
            appearance,
            "Let Spotlight find files inside archives?",
            &format!(
                "ArcForge installs {DISPLAY_PATH} for your account only. Spotlight then indexes the names of the files inside 7z, RAR, compressed TAR, XAR, RPM, Debian and other archives, so a search for a file also finds the archive that holds it.\n\nNothing is unpacked, and archives that need a password are left out. macOS indexes ZIP and TAR archives itself."
            ),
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
    ConfirmRemoval(Reviewed),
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
            reindex(
                &importer.installed,
                &importer.installed,
                Until::Listed,
                None,
            );
            Ok(Reply::Report(
                "The Spotlight importer is installed.",
                "Once macOS has loaded it, usually within a minute, Spotlight indexes your archives in the background. It can take a while before a search finds the files inside them.".into(),
            ))
        }
        Task::Remove => match importer.installed_copy()? {
            None => Ok(Reply::Report(
                "The Spotlight importer isn’t installed.",
                format!("Nothing is installed at {DISPLAY_PATH}."),
            )),
            Some(reviewed) => Ok(Reply::ConfirmRemoval(reviewed)),
        },
    }
}

fn remove(reviewed: &Reviewed) -> Result<Reply, Problem> {
    let importer = importer().ok_or(Problem::NoImporter)?;
    importer.remove_reviewed(reviewed)?;
    // Give Spotlight a private copy of the supported types so it can
    // finish reindexing after the user moves the app to the Trash.
    let copy = tempfile::Builder::new()
        .prefix("arcforge-spotlight-")
        .tempdir()
        .ok();
    if let Some(copy) = copy
        && files::copy_tree(&importer.bundled, &copy.path().join(files::NAME)).is_ok()
    {
        let copy = copy.keep();
        reindex(
            &importer.installed,
            &copy.join(files::NAME),
            Until::Unlisted,
            Some(&copy),
        );
    } else {
        reindex(
            &importer.installed,
            &importer.bundled,
            Until::Unlisted,
            None,
        );
    }
    Ok(Reply::Report(
        "The Spotlight importer was removed.",
        "Once macOS has let go of it, usually within a few minutes, ArcForge asks Spotlight to index your archives again without it. Until Spotlight finishes, a search can still find files inside them.".into(),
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
            inspect_importer();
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
        Ok(Reply::ConfirmRemoval(reviewed)) => {
            show(
                appearance,
                "Remove the Spotlight importer?",
                &format!(
                    "ArcForge removes {DISPLAY_PATH} for your account only. Spotlight reindexes archives in the background. Search results may still include names inside archives until it finishes."
                ),
                &["Remove"],
                true,
                move |answer| {
                    if answer == Some(0) {
                        run(appearance, move || remove(&reviewed));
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::{Until, reindex_later};

    /// A stand-in for `mdimport`: `-L` lists the installed path for the
    /// first `$LISTED` calls, then not; `-r` is recorded.
    fn fake_mdimport(folder: &Path, installed: &Path, listed_calls: u32) -> std::path::PathBuf {
        let tool = folder.join("mdimport");
        fs::write(
            &tool,
            format!(
                "#!/bin/sh\nlog={log}\nif [ \"$1\" = -L ]; then\n  n=$(/usr/bin/grep -c L \"$log\" 2>/dev/null || echo 0)\n  echo L >> \"$log\"\n  if [ \"$n\" -lt {listed_calls} ]; then echo '    \"{installed}\",'; fi\n  echo '    \"/System/Library/Spotlight/PDF.mdimporter\",'\nelse\n  echo \"$1 $2\" >> \"$log\"\nfi\n",
                log = folder.join("log").display(),
                installed = installed.display(),
            ),
        )
        .unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        tool
    }

    fn calls(folder: &Path) -> Vec<String> {
        fs::read_to_string(folder.join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn a_removal_asks_spotlight_once_it_no_longer_lists_the_importer() {
        let folder = tempfile::tempdir().unwrap();
        let installed = folder
            .path()
            .join("Library/Spotlight/ArcForgeSpotlight.mdimporter");
        let copy = folder.path().join("copy");
        fs::create_dir_all(copy.join("ArcForgeSpotlight.mdimporter")).unwrap();
        let claims = copy.join("ArcForgeSpotlight.mdimporter");
        let tool = fake_mdimport(folder.path(), &installed, 2);
        let status = reindex_later(&installed, &claims, Until::Unlisted, 60, Some(&copy), &tool)
            .unwrap()
            .wait()
            .unwrap();
        assert!(status.success());
        // Listed twice, then gone: -r only after the third look.
        assert_eq!(
            calls(folder.path()),
            ["L", "L", "L", &format!("-r {}", claims.display())]
        );
        assert!(!copy.exists(), "the temporary copy is deleted");
    }

    #[test]
    fn an_install_asks_once_spotlight_lists_it_and_a_wait_that_runs_out_still_asks() {
        let folder = tempfile::tempdir().unwrap();
        let installed = folder.path().join("ArcForgeSpotlight.mdimporter");
        let tool = fake_mdimport(folder.path(), &installed, 1);
        // Listed at the first look.
        reindex_later(&installed, &installed, Until::Listed, 60, None, &tool)
            .unwrap()
            .wait()
            .unwrap();
        assert_eq!(
            calls(folder.path()),
            ["L", &format!("-r {}", installed.display())]
        );

        // Never listed: the wait ends at its limit, here 4 seconds, and
        // still asks. An update waits its whole time the same way.
        for until in [Until::Listed, Until::Updated] {
            let other = tempfile::tempdir().unwrap();
            let tool = fake_mdimport(other.path(), &installed, 0);
            reindex_later(&installed, &installed, until, 4, None, &tool)
                .unwrap()
                .wait()
                .unwrap();
            assert_eq!(
                calls(other.path()),
                ["L", "L", &format!("-r {}", installed.display())]
            );
        }
    }
}
