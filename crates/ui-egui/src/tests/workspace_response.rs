//! Opt-in release measurements of the workspace controller and laid-out frames.
//! Use the same ZIP and three searches as check_wayland_large_index.py.

use super::*;
use std::time::{Duration, Instant};

const ENTRIES: usize = 100_000;
const SEARCHES: [&str; 3] = ["match-099900.txt", "item-055555.txt", "match-010000.txt"];
const FIRST: &str = "match-000000.txt";

fn ms(duration: Duration) -> u128 {
    duration.as_micros().div_ceil(1000)
}

fn visible(output: &egui::FullOutput, name: &str) -> Option<egui::Pos2> {
    let (text, clip) = painted_text_rect(output, name)?;
    clip.contains(text.center()).then_some(text.center())
}

struct Replay {
    context: egui::Context,
    workspace: ArchiveWorkspace,
    frames: Vec<Duration>,
    deadline: Instant,
}

impl Replay {
    fn new() -> Self {
        let context = egui::Context::default();
        configure_style(&context);
        context.enable_accesskit();
        let workspace = ArchiveWorkspace {
            filesystem_initialized: true,
            filesystem: Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap()),
            ..ArchiveWorkspace::default()
        };
        Self {
            context,
            workspace,
            frames: Vec::new(),
            deadline: Instant::now() + Duration::from_secs(120),
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let started = Instant::now();
        assert!(
            started < self.deadline,
            "timed out: {}",
            self.workspace.status
        );
        let output = native_workspace_frame(
            &self.context,
            &mut self.workspace,
            egui::vec2(1280.0, 800.0),
            self.frames.len().try_into().unwrap(),
            events,
        );
        self.frames.push(started.elapsed());
        assert!(self.workspace.error.is_none(), "{:?}", self.workspace.error);
        output
    }

    fn next(&mut self) -> egui::FullOutput {
        std::thread::sleep(Duration::from_millis(2));
        self.frame(vec![])
    }

    fn open(&mut self, archive: &Path) -> (Duration, Duration, bool) {
        let start = Instant::now();
        self.workspace.open(archive.to_owned(), &self.context);
        let mut first = None;
        let mut progress = false;
        loop {
            let frame = self.next();
            if self.workspace.document.is_none() {
                progress |= self
                    .workspace
                    .status
                    .starts_with("Reading archive metadata")
                    || self.workspace.status.starts_with("Reading entries")
                    || self.workspace.status.starts_with("Preparing the list");
                if visible(&frame, FIRST).is_some()
                    && visible(&frame, "Entries indexed so far").is_some()
                {
                    first.get_or_insert_with(|| start.elapsed());
                }
            } else if self.workspace.current.is_none()
                && self.workspace.rows.len() == ENTRIES
                && visible(&frame, "item-000001.txt").is_some()
            {
                let indexed = start.elapsed();
                assert!(progress);
                return (first.unwrap_or(indexed), indexed, first.is_some());
            }
        }
    }

    fn find(&mut self, name: &str) -> (u128, u128) {
        let start = Instant::now();
        self.workspace
            .dispatch_command(WorkspaceCommand::SearchQuery(name.into()), &self.context);
        let pos = loop {
            let mut frame = self.next();
            if self.workspace.applied_query == name && self.workspace.rows.len() == 1 {
                // The search field also displays this exact text.
                let list = self.workspace.list_rect.unwrap();
                frame
                    .shapes
                    .retain(|shape| list.intersects(shape.clip_rect));
                if let Some(pos) = visible(&frame, name) {
                    assert!(
                        list.contains(pos),
                        "outside archive rows: {pos:?}, {list:?}"
                    );
                    break pos;
                }
            }
        };
        let filtered = start.elapsed();
        assert!(self.workspace.selected.is_none());
        let start = Instant::now();
        for pressed in [true, false] {
            self.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        let selected = start.elapsed();
        let entry = self.workspace.selected.unwrap_or_else(|| {
            panic!(
                "no selection after clicking {name} at {pos:?}: {}",
                self.workspace.status
            )
        });
        let snapshot = &self.workspace.document.as_ref().unwrap().snapshot;
        assert_eq!(
            snapshot
                .entries
                .iter()
                .find(|row| row.id == entry)
                .unwrap()
                .name
                .display,
            name
        );
        while self.workspace.current.is_some() {
            self.next();
        }
        let preview = &self.workspace.preview.as_ref().unwrap().preview;
        assert_eq!(preview.entry_id, entry);
        assert!(preview.crc32_verified);
        let number = name.trim_end_matches(".txt").split_once('-').unwrap().1;
        assert_eq!(
            preview.bytes.as_slice(),
            format!("ArcForge index fixture {number}\n").as_bytes()
        );
        (ms(filtered), ms(selected))
    }

    // Use a separate open for deterministic input in the middle of indexing.
    // No hold is used for the time to first row or the complete index.
    fn interrupt(&mut self, archive: &Path, next: &Path) -> (Duration, Duration) {
        let hold = jobs::open_hold::arm_preparation(archive);
        self.workspace.open(archive.to_owned(), &self.context);
        let row_visible = |frame: &egui::FullOutput, index: usize| {
            visible(frame, &format!("item-{index:06}.txt")).is_some()
        };
        let last = loop {
            let output = self.next();
            if let Some(sample) = hold.held()
                && visible(&output, FIRST).is_some()
            {
                assert!((1..ENTRIES as u64).contains(&sample.entries));
                break (1..64).rev().find(|&i| row_visible(&output, i)).unwrap();
            }
        };
        assert!(
            (5..63).contains(&last),
            "unexpected last visible row {last}"
        );
        assert!(self.workspace.document.is_none());
        let pane = crate::pane_focus::Pane::Archive.id();
        self.context.memory_mut(|memory| memory.request_focus(pane));
        let start = Instant::now();
        let page = |pressed| egui::Event::Key {
            key: egui::Key::PageDown,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![page(true)]);
        let mut scrolled = self.frame(vec![page(false)]);
        loop {
            if visible(&scrolled, FIRST).is_none()
                && !row_visible(&scrolled, last - 2)
                && row_visible(&scrolled, last + 3)
            {
                break;
            }
            scrolled = self.next();
        }
        let paged = start.elapsed();
        assert!(self.context.memory(|memory| memory.has_focus(pane)));
        let start = Instant::now();
        self.workspace
            .dispatch_command(WorkspaceCommand::CancelOperation, &self.context);
        // Opening another archive also cancels this job. Require Stop to work on its own.
        assert!(self.workspace.current.is_none());
        assert!(self.workspace.opening_rows.is_none());
        assert!(self.workspace.document.is_none());
        self.workspace.open(next.to_owned(), &self.context);
        while visible(&self.next(), "next.txt").is_none() {}
        let stopped = start.elapsed();
        hold.release();
        while self.workspace.worker.as_ref().unwrap().opens_running() > 0 {
            self.next();
        }
        let frame = self.next();
        assert!(visible(&frame, "next.txt").is_some());
        assert!(visible(&frame, FIRST).is_none());
        assert!(self.workspace.opening_rows.is_none());
        assert_eq!(self.workspace.rows.len(), 1);
        assert_eq!(
            self.workspace.document.as_ref().unwrap().snapshot.path(),
            next
        );
        (paged, stopped)
    }
}

#[test]
#[ignore = "release measurement with scripts/generate_archive_index_fixture.py"]
fn measure_workspace_response() {
    let archive = PathBuf::from(
        std::env::var_os("ARCFORGE_INDEX_FIXTURE").expect("set ARCFORGE_INDEX_FIXTURE"),
    );
    let archive = fs::canonicalize(archive).unwrap();
    let mut replay = Replay::new();
    let (first, indexed, partial) = replay.open(&archive);
    let timings = SEARCHES.map(|name| replay.find(name));
    drop(replay.workspace);
    let small = Fixture::new(b"next.txt");
    let mut canceled = Replay::new();
    let (page, stop) = canceled.interrupt(&archive, &small.path);
    let mut frames = replay.frames;
    frames.append(&mut canceled.frames);
    frames.sort_unstable();
    println!(
        "DESKTOP-INDEX | {}",
        serde_json::json!({
            "entries": ENTRIES, "frames": frames.len(), "partial_rows": partial,
            "first_rows_ms": ms(first), "indexed_ms": ms(indexed),
            "filter_ms": timings.map(|(time, _)| time), "select_ms": timings.map(|(_, time)| time),
            "page_ms": ms(page), "stop_to_next_row_ms": ms(stop),
            "frame_p95_ms": ms(frames[(frames.len() * 95).div_ceil(100) - 1]),
            "frame_max_ms": ms(*frames.last().unwrap()),
        })
    );
}
