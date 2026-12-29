//! The direct-download editions manage a link to their bundled CLI.
//! Only the native questions and reports run on the AppKit thread.

mod link;

use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use objc2_foundation::NSOperationQueue;

use self::link::{Change, Link, Problem, Scope, State};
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

fn inspect_links() {
    let installed = [Scope::User, Scope::System]
        .into_iter()
        .any(|scope| Link::new(scope).is_ok_and(|link| link.installed()));
    INSTALLED.store(installed, Ordering::Release);
}

pub(super) fn refresh() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        WORKING.store(true, Ordering::Release);
        if std::thread::Builder::new()
            .name("afc-link".into())
            .spawn(|| {
                inspect_links();
                WORKING.store(false, Ordering::Release);
            })
            .is_err()
        {
            WORKING.store(false, Ordering::Release);
        }
    });
}

pub(super) fn available() -> bool {
    !WORKING.load(Ordering::Acquire)
}

pub(super) fn choose(task: Task, appearance: Appearance) {
    let (question, other, switch) = match task {
        Task::Install => (
            "Where do you want to install the command-line tool afc?",
            Task::Remove,
            "Remove a Link…",
        ),
        Task::Remove => (
            "Where do you want to remove the command-line tool afc?",
            Task::Install,
            "Install or Repair…",
        ),
    };
    let detail = "Only for Me uses ~/.local/bin. All Users uses /usr/local/bin and requires administrator approval. Only the link changes. The tool stays inside ArcForge.";
    show(
        appearance,
        question,
        detail,
        &["Only for Me", "All Users…", switch],
        false,
        move |answer| {
            let scope = match answer {
                Some(0) => Scope::User,
                Some(1) => Scope::System,
                // A user link and a system link can have different owners.
                // Switching tasks never carries over a scope or an approval.
                Some(2) => return choose(other, appearance),
                _ => return,
            };
            work(appearance, scope, move || prepare(task, scope));
        },
    );
}

#[derive(Clone)]
enum Reply {
    Report(&'static str, String),
    Confirm(Link, Change, &'static str),
}

fn display_folder(scope: Scope) -> &'static str {
    match scope {
        Scope::User => "~/.local/bin",
        Scope::System => "/usr/local/bin",
    }
}

fn display_path(scope: Scope) -> String {
    format!("{}/afc", display_folder(scope))
}

fn prepare(task: Task, scope: Scope) -> Result<Reply, Problem> {
    let link = Link::new(scope)?;
    if task == Task::Install {
        link.check_source()?;
    }
    let state = link.inspect()?;
    let (id, description) = match state {
        State::Missing | State::Old(_) if task == Task::Install => {
            return apply(&link, &Change::Install);
        }
        State::Old(id) => {
            return Ok(Reply::Confirm(
                link,
                Change::Retire(id),
                "There is no afc link. This is the arcforge-cli link that an earlier version of ArcForge made.",
            ));
        }
        State::Missing => {
            return Ok(Reply::Report(
                "There’s no link to remove.",
                format!("Nothing is installed at {}.", display_path(link.scope)),
            ));
        }
        State::Current(_) if task == Task::Install => {
            return Ok(installed(&link, "afc is already installed.", false));
        }
        State::Current(id) => (id, "This link points to the current copy of ArcForge."),
        State::Stale(id) => (
            id,
            "This link points to a missing or unusable command-line tool.",
        ),
        State::Other(id) => (id, "This link points to another copy of ArcForge."),
    };
    let change = match task {
        Task::Install => Change::Repair(id),
        Task::Remove => Change::Remove(id),
    };
    Ok(Reply::Confirm(link, change, description))
}

/// The sentence about the link of an earlier version, when it went.
const RETIRED: &str = "\n\nThe arcforge-cli link of an earlier version of ArcForge was removed. The program is called afc now.";

fn apply(link: &Link, change: &Change) -> Result<Reply, Problem> {
    let retired = link.apply(change)?;
    Ok(match change {
        Change::Remove(_) => Reply::Report(
            "The command-line link was removed.",
            format!(
                "Removed {}. The tool is still in the app.{}",
                display_path(link.scope),
                if retired { RETIRED } else { "" }
            ),
        ),
        Change::Retire(_) => Reply::Report(
            "The old command-line link was removed.",
            format!(
                "Removed {}/{}. The tool is still in the app, and its name is afc now.",
                display_folder(link.scope),
                link::OLD_TOOL
            ),
        ),
        Change::Repair(_) => installed(link, "The command-line link was repaired.", retired),
        Change::Install => installed(link, "afc is installed.", retired),
    })
}

fn installed(link: &Link, title: &'static str, retired: bool) -> Reply {
    Reply::Report(
        title,
        installed_detail(link, &std::env::var_os("PATH").unwrap_or_default(), retired),
    )
}

fn installed_detail(link: &Link, path: &std::ffi::OsStr, retired: bool) -> String {
    let mut detail = format!(
        "Linked {} to this copy of ArcForge.",
        display_path(link.scope)
    );
    if retired {
        detail.push_str(RETIRED);
    }
    let folder = match link.scope {
        Scope::User => "$HOME/.local/bin",
        Scope::System => "/usr/local/bin",
    };
    if !link.in_path(path) {
        detail.push_str(&format!("\n\n{folder} isn’t on ArcForge’s PATH. If your shell also needs it, add this line to ~/.zshrc for zsh:\n\nexport PATH=\"{folder}:$PATH\""));
    } else if let Some(other) = link.shadowed_by(path) {
        detail.push_str(&format!(
            "\n\nAnother program called afc comes first on ArcForge’s PATH:\n\n{}\n\nA shell with the same PATH runs that one. Put {folder} before its folder in PATH, or run ArcForge’s tool by its full path:\n\n{}",
            other.display(),
            link.source().display()
        ));
    }
    detail.push_str("\n\nOpen a new Terminal window and run afc --version.");
    detail
}

/// Why the link was not made: the place is taken. The report names what is
/// there and the program that works without a link.
fn conflict(scope: Scope) -> Option<Reply> {
    let link = Link::new(scope).ok()?;
    let occupant = link.occupant()?;
    Some(Reply::Report(
        "Another afc is already there.",
        format!(
            "{} is {occupant}, which ArcForge didn’t create. ArcForge doesn’t replace it.\n\nRun ArcForge’s tool by its full path:\n\n{}\n\nOr remove or rename the other afc, then try again.",
            display_path(scope),
            link.source().display()
        ),
    ))
}

fn work(
    appearance: Appearance,
    scope: Scope,
    job: impl FnOnce() -> Result<Reply, Problem> + Send + 'static,
) {
    if WORKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let started = std::thread::Builder::new()
        .name("afc-link".into())
        .spawn(move || {
            let answer = match job() {
                Err(Problem::Conflict) => conflict(scope).ok_or(Problem::Conflict),
                answer => answer,
            };
            inspect_links();
            let finish = RcBlock::new(move || {
                WORKING.store(false, Ordering::Release);
                present(appearance, scope, answer.clone());
            });
            // SAFETY: The queue copies the block. It captures only owned,
            // Send data. Only the main queue calls it and touches AppKit.
            unsafe { NSOperationQueue::mainQueue().addOperationWithBlock(&finish) };
        });
    if started.is_err() {
        WORKING.store(false, Ordering::Release);
        present(appearance, scope, Err(Problem::Failed));
    }
}

fn present(appearance: Appearance, scope: Scope, result: Result<Reply, Problem>) {
    let (title, detail) = match result {
        Ok(Reply::Confirm(link, change, reason)) => {
            let removing = matches!(change, Change::Remove(_) | Change::Retire(_));
            let (question, action) = if removing {
                ("Remove this command-line link?", "Remove")
            } else {
                ("Link afc to this copy of ArcForge?", "Repair Link")
            };
            show(
                appearance,
                question,
                &format!(
                    "{reason}\n\n{}",
                    match change {
                        Change::Retire(_) =>
                            format!("{}/{}", display_folder(link.scope), link::OLD_TOOL),
                        _ => display_path(link.scope),
                    }
                ),
                &[action],
                removing,
                move |answer| {
                    if answer == Some(0) {
                        work(appearance, link.scope, move || apply(&link, &change));
                    }
                },
            );
            return;
        }
        Ok(Reply::Report(title, detail)) => (title, detail),
        Err(problem) => {
            let detail = match problem {
                Problem::Conflict => {
                    "ArcForge didn’t create the existing file or link, or it changed. Check it in Finder before trying again."
                }
                Problem::Folder => {
                    "Choose a location with a real folder. Check the folder and its permissions."
                }
                Problem::Transient => {
                    "Move ArcForge to Applications, open it there, then install the tool."
                }
                Problem::NotInApplications => {
                    "To install for all users, first move ArcForge to /Applications and open it there."
                }
                Problem::NoTool => "Open the installed ArcForge app that includes afc.",
                Problem::Failed => {
                    "Check that the folder is writable and allows links, then try again."
                }
                Problem::Canceled => return,
            };
            let destination = display_path(scope);
            (
                "ArcForge couldn’t change the command-line link.",
                format!("{destination}\n\n{detail}"),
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
        eprintln!("arcforge: could not show the command-line tool alert: {error}");
    }
}
