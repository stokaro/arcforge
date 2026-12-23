//! macOS does not eject a volume that a program uses. Name the program, and
//! take the volume away from it only after the user has said so.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::{Duration, Instant};

use arcforge_platform_fs::archive_folders::{MountKey, MountedArchive};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::FolderUser;
use crate::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use crate::{Appearance, ArchiveWorkspace, PickerRepaint, WorkspaceCommand};

/// A folder and why it could not be ejected.
pub(super) struct Refused {
    pub key: MountKey,
    pub label: String,
    pub reason: String,
}

/// What a program would lose.
const LOSS: &str = "A program that still reads a file from it gets an error.";

fn question(refused: &Refused, appearance: Appearance) -> NativeAlert {
    let label = arcforge_core::archive::escape_display(&refused.label);
    let reason = arcforge_core::archive::escape_display(&refused.reason);
    NativeAlert {
        question: format!("“{label}” is still in use"),
        detail: format!(
            "{reason} Close its files and try again, or eject the folder anyway. {LOSS}"
        ),
        details: None,
        actions: vec![
            AlertAction {
                label: "Try Again".into(),
                access_key: 'T',
            },
            AlertAction {
                label: "Eject Anyway".into(),
                access_key: 'E',
            },
        ],
        loses_data: false,
        destructive: Some(1),
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance,
        close_requested: None,
    }
}

fn quit_question(users: &[FolderUser], appearance: Appearance) -> NativeAlert {
    let escape = arcforge_core::archive::escape_display;
    let row = |user: &FolderUser| {
        let program = user.program.as_deref().map(escape);
        let program = program.as_deref().unwrap_or("not known");
        format!("“{}”: {program}", escape(&user.label))
    };
    let known = users.iter().any(|user| user.program.is_some());
    let detail = match users {
        [one] => {
            let label = escape(&one.label);
            let start = match &one.program {
                Some(program) => {
                    format!("“{}” is using the folder of “{label}”.", escape(program))
                }
                None => format!(
                    "ArcForge could not check whether a program is using the folder of “{label}”."
                ),
            };
            format!("{start} Quitting ArcForge ejects it. {LOSS}")
        }
        _ => {
            let start = if known {
                "Programs are using these folders:"
            } else {
                "ArcForge could not check whether programs are using these folders:"
            };
            let rows: Vec<_> = if known {
                users.iter().map(row).collect()
            } else {
                users.iter().map(|user| escape(&user.label)).collect()
            };
            format!(
                "{start}\n{}\n\nQuitting ArcForge ejects them. {LOSS}",
                rows.join("\n")
            )
        }
    };
    let question = if known {
        "Quit ArcForge while a folder is in use?"
    } else {
        "Quit ArcForge while a folder may be in use?"
    };
    NativeAlert {
        question: question.into(),
        detail,
        details: None,
        actions: vec![AlertAction {
            label: "Quit and Eject".into(),
            access_key: 'Q',
        }],
        loses_data: true,
        destructive: Some(0),
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance,
        close_requested: None,
    }
}

pub(super) struct Eject {
    refused: Refused,
    asking: Option<NativeAlertFuture>,
}

impl Eject {
    pub(super) fn ask(refused: Refused) -> Self {
        Self {
            refused,
            asking: None,
        }
    }
}

/// Quitting ends the helper, and with it every folder.
#[derive(Default)]
pub(super) enum Quit {
    #[default]
    No,
    /// Which programs use a folder?
    Looking {
        users: Receiver<Vec<FolderUser>>,
        since: Instant,
    },
    Asking {
        users: Vec<FolderUser>,
        answer: Option<NativeAlertFuture>,
    },
    Agreed,
}

/// The answer takes a moment. The window says so only if it takes longer.
const MOMENT: Duration = Duration::from_secs(1);

impl super::Folders {
    /// Whether quitting waits for the names of the programs.
    pub(super) fn looks_for_users(&self) -> bool {
        matches!(&self.quit, Quit::Looking { since, .. } if since.elapsed() >= MOMENT)
    }

    /// Closing was canceled for any reason. The next time asks again.
    pub(crate) fn forget_quit(&mut self) {
        self.quit = Quit::No;
    }
}

impl ArchiveWorkspace {
    /// The user agreed to quit, or no program uses a folder.
    pub fn agreed_to_eject_folders(&self) -> bool {
        matches!(self.archive_folders.quit, Quit::Agreed)
    }

    /// Whether any archive is open in Finder.
    pub fn has_archive_folders(&self) -> bool {
        self.folder_session()
            .is_some_and(|session| !(session.snapshot)().is_empty())
    }

    /// The last window closes, and the program with it. True while it has to
    /// stay for an answer.
    pub(crate) fn hold_quit_for_folders(&mut self) -> bool {
        if !self.quits_with_window {
            self.archive_folders.quit = Quit::No;
            return false;
        }
        if matches!(self.archive_folders.quit, Quit::Agreed) {
            return false;
        }
        if matches!(self.archive_folders.quit, Quit::No) {
            if !self.has_archive_folders() {
                return false;
            }
            let Some(session) = self.folder_session() else {
                return false;
            };
            let (sender, users) = mpsc::channel();
            let context = self.repaint.clone();
            if let Some(context) = &self.repaint {
                context.request_repaint_after(MOMENT);
            }
            // Without the thread the receiver finds that nobody answers.
            let _ = std::thread::Builder::new()
                .name("archive-folder-users".into())
                .spawn(move || {
                    let _ = sender.send((session.users)());
                    if let Some(context) = context {
                        context.request_repaint();
                    }
                });
            let since = Instant::now();
            self.archive_folders.quit = Quit::Looking { users, since };
        }
        if let Quit::Looking { users, .. } = &self.archive_folders.quit {
            let users = match users.try_recv() {
                Ok(users) => users,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => self.unknown_users(),
            };
            if users.is_empty() {
                self.archive_folders.quit = Quit::Agreed;
                return false;
            }
            self.archive_folders.quit = Quit::Asking {
                users,
                answer: None,
            };
        }
        true
    }

    /// Any folder may be in use.
    fn unknown_users(&self) -> Vec<FolderUser> {
        let unknown = |folder: MountedArchive| FolderUser {
            label: folder.label,
            program: None,
        };
        let session = self.folder_session();
        let folders = session.map(|session| (session.snapshot)());
        folders.into_iter().flatten().map(unknown).collect()
    }

    /// The desktop says whether closing this window ends the program.
    pub fn set_quits_with_window(&mut self, quits: bool) {
        self.quits_with_window = quits;
    }

    pub(crate) fn service_folder_eject<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
        let mut task = TaskContext::from_waker(&waker);
        if let Some(mut eject) = self.archive_folders.eject.take() {
            if eject.asking.is_none() {
                let alert = question(&eject.refused, self.appearance);
                eject.asking = present_alert(&mut self.native_alerts, alert, parent);
            }
            match eject.asking.as_mut().map(|a| a.as_mut().poll(&mut task)) {
                Some(Poll::Pending) => self.archive_folders.eject = Some(eject),
                Some(Poll::Ready(NativeAlertAnswer::Action(choice))) => {
                    let key = eject.refused.key;
                    let command = if choice == 0 {
                        WorkspaceCommand::UnmountArchive(key)
                    } else {
                        WorkspaceCommand::EjectArchiveByForce(key)
                    };
                    self.start_folder_command(command, None, context);
                }
                Some(Poll::Ready(NativeAlertAnswer::Cancel)) => {
                    self.status = "The folder stays open.".into();
                }
                _ => self.error = Some(eject.refused.reason),
            }
            context.request_repaint();
        }
        if let Quit::Asking { users, answer } = &mut self.archive_folders.quit {
            if answer.is_none() {
                let alert = quit_question(users, self.appearance);
                *answer = present_alert(&mut self.native_alerts, alert, parent);
            }
            let ready = match answer.as_mut().map(|a| a.as_mut().poll(&mut task)) {
                Some(Poll::Pending) => return,
                Some(Poll::Ready(answer)) => Some(answer),
                None => None,
            };
            if ready == Some(NativeAlertAnswer::Action(0)) {
                self.archive_folders.quit = Quit::Agreed;
            } else {
                self.archive_folders.quit = Quit::No;
                self.window_close_canceled = true;
            }
            context.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quit_question_names_every_program() {
        let user = |label: &str, program: Option<&str>| FolderUser {
            label: label.into(),
            program: program.map(str::to_owned),
        };
        let users = [
            user("One.zip", Some("Preview")),
            user("Two.zip", Some("cp")),
            user("Three.zip", None),
        ];
        let one = quit_question(&users[..1], Appearance::System).detail;
        assert!(one.contains("“Preview” is using the folder of “One.zip”"));
        let all = quit_question(&users, Appearance::System);
        assert!(all.question.ends_with("is in use?"));
        assert!(
            all.detail
                .contains("“One.zip”: Preview\n“Two.zip”: cp\n“Three.zip”: not known")
        );
        // Return must not take a file away from a program.
        assert!(all.loses_data);
        // It must not sound as if no program used it.
        let unknown = quit_question(&users[2..], Appearance::System);
        assert!(unknown.question.ends_with("may be in use?"));
        assert!(unknown.detail.contains("could not check"));
        assert!(unknown.loses_data);
    }
}
