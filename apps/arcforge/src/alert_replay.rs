//! Developer-only replay of the alert inventory (#210): a real window with a
//! real archive shows every alert through the presenter the application
//! installs, and records which button each key chose.
//!
//! The inventory comes from the interface tests, which write every alert
//! they raise to `ARCFORGE_ALERT_INVENTORY`. Each alert is shown twice, so a
//! driver can press Return the first time and Escape the second time.

use std::fs::File;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Wake, Waker};

use arcforge_ui_egui::{
    AlertAction, AlertKind, Appearance, ArchiveWorkspace, Dismiss, NativeAlert, NativeAlertAnswer,
    NativeAlertFuture,
};
use eframe::egui;
use serde_json::{Value, json};

const ROUNDS: [&str; 2] = ["Return", "Escape"];

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Options {
    pub inventory: PathBuf,
    /// A new file for one JSON line per answer.
    pub answers: PathBuf,
    pub archive: PathBuf,
}

pub(crate) fn run(options: Options) -> ExitCode {
    let complete = Arc::new(AtomicBool::new(false));
    let session = match Session::new(&options, complete.clone()) {
        Ok(session) => session,
        Err(error) => {
            eprintln!("arcforge alert replay: {error}");
            return ExitCode::FAILURE;
        }
    };
    arcforge_ui_egui::typography::prepare();
    let result = eframe::run_native(
        "ArcForge",
        super::platform::native_options(None),
        Box::new(move |context| {
            let mut workspace = super::desktop_workspace(Some(options.archive));
            super::platform::install_clipboard(&context.egui_ctx, false);
            super::platform::install_alerts(&mut workspace);
            super::platform::install_file_icons(&mut workspace, &context.egui_ctx);
            Ok(Box::new(super::DesktopApp {
                workspace,
                alert_replay: Some(session),
                ..Default::default()
            }))
        }),
    );
    if let Err(error) = result {
        eprintln!("arcforge alert replay: could not run the native window: {error}");
        return ExitCode::FAILURE;
    }
    if complete.load(Ordering::Acquire) {
        ExitCode::SUCCESS
    } else {
        eprintln!("arcforge alert replay: the window closed before every alert was answered");
        ExitCode::FAILURE
    }
}

struct Repaint(egui::Context);

impl Wake for Repaint {
    fn wake(self: Arc<Self>) {
        self.0.request_repaint();
    }
}

pub(crate) struct Session {
    alerts: Vec<NativeAlert>,
    answers: File,
    /// The alert and round to show next, counted from zero.
    next: usize,
    shown: Option<NativeAlertFuture>,
    complete: Arc<AtomicBool>,
}

impl Session {
    fn new(options: &Options, complete: Arc<AtomicBool>) -> Result<Self, String> {
        let inventory = std::fs::read_to_string(&options.inventory)
            .map_err(|error| format!("read the inventory: {error}"))?;
        let alerts = inventory
            .lines()
            .map(|line| {
                serde_json::from_str(line)
                    .ok()
                    .and_then(|value| alert(&value))
                    .ok_or_else(|| format!("not an alert of the inventory: {line}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if alerts.is_empty() {
            return Err("the inventory is empty".into());
        }
        Ok(Self {
            alerts,
            answers: File::create_new(&options.answers)
                .map_err(|error| format!("create the file of answers: {error}"))?,
            next: 0,
            shown: None,
            complete,
        })
    }

    pub(crate) fn after_frame(
        &mut self,
        workspace: &mut ArchiveWorkspace,
        context: &egui::Context,
        frame: &eframe::Frame,
    ) {
        if self.complete.load(Ordering::Acquire) || !workspace.ready_for_native_capture_alerts() {
            return;
        }
        let (index, round) = (self.next / ROUNDS.len(), self.next % ROUNDS.len());
        let alert = &self.alerts[index];
        if self.shown.is_none() {
            self.shown = workspace.show_native_capture_alert(alert.clone(), frame);
        }
        let Some(future) = &mut self.shown else {
            return;
        };
        let waker = Waker::from(Arc::new(Repaint(context.clone())));
        let Poll::Ready(answer) = future.as_mut().poll(&mut Context::from_waker(&waker)) else {
            return;
        };
        self.shown = None;
        workspace.end_native_capture_alert();
        let answer = match answer {
            NativeAlertAnswer::Action(index) => json!({"action": alert.actions[index].label}),
            NativeAlertAnswer::Cancel => json!({"dismissed": alert.dismiss.label()}),
            NativeAlertAnswer::Unavailable(reason) => json!({"unavailable": reason}),
        };
        let line = json!({
            "alert": index,
            "round": ROUNDS[round],
            "question": alert.question,
            "answer": answer,
        });
        writeln!(self.answers, "{line}").expect("write the answer");
        self.next += 1;
        if self.next == self.alerts.len() * ROUNDS.len() {
            self.complete.store(true, Ordering::Release);
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            context.request_repaint();
        }
    }
}

/// The alert of one inventory line.
fn alert(value: &Value) -> Option<NativeAlert> {
    let text = |name: &str| value[name].as_str().map(str::to_owned);
    let flag = |name: &str| value[name].as_bool();
    let alert = NativeAlert {
        question: text("question")?,
        detail: text("detail")?,
        details: text("details"),
        actions: value["actions"]
            .as_array()?
            .iter()
            .map(|action| {
                Some(AlertAction {
                    label: action["label"].as_str()?.to_owned().into(),
                    access_key: action["access_key"].as_str()?.chars().next()?,
                })
            })
            .collect::<Option<_>>()?,
        loses_data: flag("loses_data")?,
        destructive: value["destructive"]
            .as_u64()
            .and_then(|index| usize::try_from(index).ok()),
        document_close: flag("document_close")?,
        kind: match value["kind"].as_str()? {
            "question" => AlertKind::Question,
            "information" => AlertKind::Information,
            "warning" => AlertKind::Warning,
            "error" => AlertKind::Error,
            _ => return None,
        },
        dismiss: match value["dismiss"].as_str()? {
            "cancel" => Dismiss::Cancel,
            "ok" => Dismiss::Ok,
            "done" => Dismiss::Done,
            "keep_writing" => Dismiss::KeepWriting,
            _ => return None,
        },
        appearance: match value["appearance"].as_str()? {
            "system" => Appearance::System,
            "light" => Appearance::Light,
            "dark" => Appearance::Dark,
            _ => return None,
        },
        close_requested: None,
    };
    (value["default"].as_str()? == alert.default_label()).then_some(alert)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inventory_line_becomes_the_alert_it_describes() {
        let mut line = json!({
            "question": "Discard?", "detail": "One\nTwo", "details": null,
            "actions": [{"label": "Discard", "access_key": "D"}],
            "loses_data": true, "destructive": 0, "document_close": false,
            "kind": "warning", "dismiss": "cancel", "appearance": "system", "default": "Cancel",
        });
        let read = alert(&line).expect("an alert");
        assert_eq!(read.actions[0].label, "Discard");
        assert_eq!((read.destructive, read.loses_data), (Some(0), true));
        assert_eq!(read.default_action(), None);
        // A default that this build does not choose is a stale inventory.
        line["default"] = json!("Discard");
        assert!(alert(&line).is_none());
    }
}
