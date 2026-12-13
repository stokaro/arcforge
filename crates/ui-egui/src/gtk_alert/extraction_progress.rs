//! Streams the latest progress view to a single owned GTK helper. The
//! sender, response reader, and child lifetime never block the UI thread.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use arcforge_core::settings::Appearance;

use crate::ExtractionProgressView;

const POLL: Duration = Duration::from_millis(40);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const OPEN_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Ready(u32),
    Cancel,
    Background,
    Closed,
}

pub struct Window {
    serial: u64,
    sample: Arc<Mutex<Option<ExtractionProgressView>>>,
    events: mpsc::Receiver<Event>,
}

impl Window {
    pub fn start(
        path: &Path,
        parent: &str,
        appearance: Appearance,
        sample: ExtractionProgressView,
        context: &egui::Context,
    ) -> std::io::Result<Self> {
        let serial = sample.serial;
        let sample = Arc::new(Mutex::new(Some(sample)));
        let (send, events) = mpsc::channel();

        let mut command = Command::new(path);
        command
            .arg("--extraction-progress")
            .arg(format!("--parent={parent}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if let Some(backend) = super::backend(Some(parent)) {
            command.env("GDK_BACKEND", backend);
        }
        match appearance {
            Appearance::System => {}
            Appearance::Light => {
                command.arg("--color-scheme=light");
            }
            Appearance::Dark => {
                command.arg("--color-scheme=dark");
            }
        }

        let latest = sample.clone();
        let repaint = context.clone();
        std::thread::Builder::new()
            .name("arcforge-extraction-dialog".into())
            .spawn(move || {
                if let Err(error) = run(&mut command, &latest, &send, &repaint) {
                    eprintln!("arcforge: could not show extraction progress: {error}");
                }
                let _ = send.send(Event::Closed);
                repaint.request_repaint();
            })?;
        Ok(Self {
            serial,
            sample,
            events,
        })
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn update(&self, sample: ExtractionProgressView) {
        if sample.serial == self.serial
            && let Ok(mut latest) = self.sample.lock()
            && latest.is_some()
        {
            *latest = Some(sample);
        }
    }

    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter()
    }

    /// Withdraw this presentation without sending a user action.
    pub fn withdraw(&self) {
        if let Ok(mut latest) = self.sample.lock() {
            *latest = None;
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.withdraw();
    }
}

fn write_sample(output: &mut impl Write, sample: &ExtractionProgressView) -> std::io::Result<()> {
    serde_json::to_writer(
        &mut *output,
        &serde_json::json!({
            "heading": sample.heading,
            "destination": sample.destination,
            "phase": sample.phase,
            "fraction": sample.fraction,
            "counts": sample.counts,
            "item": sample.item,
            "notice": sample.notice,
            "can_cancel": sample.can_cancel,
            "can_background": sample.can_background,
        }),
    )?;
    output.write_all(b"\n")
}

fn run(
    command: &mut Command,
    latest: &Mutex<Option<ExtractionProgressView>>,
    events: &mpsc::Sender<Event>,
    context: &egui::Context,
) -> std::io::Result<()> {
    let mut child = command.spawn()?;
    let pid = child.id();
    let mut input = child.stdin.take().expect("stdin was piped");
    let output = child.stdout.take().expect("stdout was piped");
    let ready = AtomicBool::new(false);
    let started = Instant::now();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mut last = None;
            loop {
                let sample = latest.lock().ok().and_then(|sample| sample.clone());
                let Some(sample) = sample else { return };
                if last.as_ref() != Some(&sample) {
                    if write_sample(&mut input, &sample).is_err() {
                        return;
                    }
                    last = Some(sample);
                }
                std::thread::sleep(POLL);
            }
        });
        let is_ready = &ready;
        scope.spawn(move || {
            // The helper prints at most a readiness signal and one action.
            for line in BufReader::new(output.take(64))
                .lines()
                .map_while(Result::ok)
            {
                let event = match line.as_str() {
                    "ready" if !is_ready.swap(true, Ordering::AcqRel) => Event::Ready(pid),
                    "cancel" if is_ready.load(Ordering::Acquire) => Event::Cancel,
                    "background" if is_ready.load(Ordering::Acquire) => Event::Background,
                    _ => return,
                };
                if events.send(event).is_err() {
                    return;
                }
                context.request_repaint();
            }
        });
        let mut withdrawing = None;
        let result = loop {
            match child.try_wait() {
                Ok(Some(_)) => break Ok(()),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(error);
                }
                Ok(None) => {}
            }
            if latest.lock().map_or(true, |sample| sample.is_none())
                && withdrawing.get_or_insert_with(Instant::now).elapsed() >= CLOSE_TIMEOUT
            {
                let _ = child.kill();
                break child.wait().map(|_| ());
            }
            if !ready.load(Ordering::Acquire) && started.elapsed() >= OPEN_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                break Err(std::io::Error::other("the window never became visible"));
            }
            std::thread::sleep(POLL);
        };
        if let Ok(mut sample) = latest.lock() {
            *sample = None;
        }
        result
    })
}
