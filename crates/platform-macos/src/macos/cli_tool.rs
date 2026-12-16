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

pub(super) fn available() -> bool {
    !WORKING.load(Ordering::Acquire)
}

pub(super) fn choose(task: Task, appearance: Appearance) {
    let question = match task {
        Task::Install => "Where do you want to install arcforge-cli?",
        Task::Remove => "Where do you want to remove arcforge-cli?",
    };
    let detail = "Only for Me uses ~/.local/bin. All Users uses /usr/local/bin and requires administrator approval. Only the link changes. The tool stays inside ArcForge.";
    show(
        appearance,
        question,
        detail,
        &["Only for Me", "All Users…"],
        false,
        move |answer| {
            let scope = match answer {
                Some(0) => Scope::User,
                Some(1) => Scope::System,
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

fn display_path(scope: Scope) -> &'static str {
    match scope {
        Scope::User => "~/.local/bin/arcforge-cli",
        Scope::System => "/usr/local/bin/arcforge-cli",
    }
}

fn prepare(task: Task, scope: Scope) -> Result<Reply, Problem> {
    let link = Link::new(scope)?;
    if task == Task::Install {
        link.check_source()?;
    }
    let state = link.inspect()?;
    let (id, description) = match state {
        State::Missing if task == Task::Install => return apply(&link, &Change::Install),
        State::Missing => {
            return Ok(Reply::Report(
                "There’s no link to remove.",
                format!("Nothing is installed at {}.", display_path(link.scope)),
            ));
        }
        State::Current(_) if task == Task::Install => {
            return Ok(installed(&link, "arcforge-cli is already installed."));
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

fn apply(link: &Link, change: &Change) -> Result<Reply, Problem> {
    link.apply(change)?;
    Ok(match change {
        Change::Remove(_) => Reply::Report(
            "The command-line link was removed.",
            format!(
                "Removed {}. The tool is still in the app.",
                display_path(link.scope)
            ),
        ),
        Change::Repair(_) => installed(link, "The command-line link was repaired."),
        Change::Install => installed(link, "arcforge-cli is installed."),
    })
}

fn installed(link: &Link, title: &'static str) -> Reply {
    let mut detail = format!(
        "Linked {} to this copy of ArcForge.",
        display_path(link.scope)
    );
    if !link.in_path(&std::env::var_os("PATH").unwrap_or_default()) {
        let folder = match link.scope {
            Scope::User => "$HOME/.local/bin",
            Scope::System => "/usr/local/bin",
        };
        detail.push_str(&format!("\n\n{folder} isn’t on ArcForge’s PATH. If your shell also needs it, add this line to ~/.zshrc for zsh:\n\nexport PATH=\"{folder}:$PATH\""));
    }
    detail.push_str("\n\nOpen a new Terminal window and run arcforge-cli --version.");
    Reply::Report(title, detail)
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
        .name("arcforge-cli-link".into())
        .spawn(move || {
            let answer = job();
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
            let removing = matches!(change, Change::Remove(_));
            let (question, action) = if removing {
                ("Remove this command-line link?", "Remove")
            } else {
                ("Link arcforge-cli to this copy of ArcForge?", "Repair Link")
            };
            show(
                appearance,
                question,
                &format!("{reason}\n\n{}", display_path(link.scope)),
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
                Problem::NoTool => "Open the installed ArcForge app that includes arcforge-cli.",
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
