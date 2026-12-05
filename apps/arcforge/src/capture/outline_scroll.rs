use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use arcforge_ui_egui::ArchiveWorkspace;
use eframe::egui;
use serde_json::{Value, json};

const FRAMES_PER_EVENT: usize = 4;

pub(super) struct Probe {
    directory: PathBuf,
    index: usize,
    next_trace: Instant,
    pending: Option<(Value, Vec<[f32; 2]>)>,
    awaiting_paint: Option<(Value, Arc<AtomicBool>)>,
}

impl Probe {
    pub(super) fn from_environment(directory: PathBuf) -> Option<Self> {
        (std::env::var("ARCFORGE_CAPTURE_OUTLINE_SCROLL").as_deref() == Ok("1")).then_some(Self {
            directory,
            index: 0,
            next_trace: Instant::now(),
            pending: None,
            awaiting_paint: None,
        })
    }

    pub(super) fn observe(
        &mut self,
        workspace: &ArchiveWorkspace,
        context: &egui::Context,
        window_id: u32,
    ) -> Result<bool, String> {
        let now = Instant::now();
        if now >= self.next_trace {
            eprintln!(
                "[outline-heartbeat] published={} collecting={} awaiting_paint={}",
                self.index,
                self.pending.is_some(),
                self.awaiting_paint.is_some()
            );
            self.next_trace = now + Duration::from_secs(1);
        }
        if self.directory.join("scroll-finished").exists() {
            return Ok(true);
        }
        let Some((list, offsets)) = workspace.capture_outline_scroll() else {
            context.request_repaint_after(Duration::from_millis(20));
            return Ok(false);
        };
        let (origin, focused) = context.input(|input| {
            let viewport = input.viewport();
            (viewport.inner_rect.map(|rect| rect.min), viewport.focused)
        });
        if self.index == 0 {
            if let (Some(origin), Some(true)) = (origin, focused)
                && workspace.capture_panes_settled()
            {
                let point = origin + list.center().to_vec2();
                self.publish(json!({
                    "process_id": std::process::id(),
                    "window_id": window_id,
                    "screen_point": [point.x, point.y],
                    "offset_and_limit": offsets,
                }))?;
            }
        } else {
            if focused != Some(true) {
                return Err("the native scroll test lost the key window".into());
            }
            let events = context.input(|input| {
                input
                    .raw
                    .events
                    .iter()
                    .filter_map(|event| {
                        if let egui::Event::MouseWheel {
                            unit,
                            delta,
                            phase,
                            source,
                            ..
                        } = event
                        {
                            Some(json!({
                                "unit": format!("{unit:?}"),
                                "delta_y": delta.y,
                                "phase": format!("{phase:?}"),
                                "source": format!("{source:?}"),
                            }))
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            });
            if let Some((_, painted)) = &self.awaiting_paint {
                if !events.is_empty() {
                    return Err(
                        "a wheel event arrived before the previous frame was presented".into(),
                    );
                }
                if painted.load(Ordering::Acquire) {
                    // This UI pass follows the paint callback and buffer swap.
                    let (mut report, _) = self.awaiting_paint.take().expect("awaiting paint");
                    report["presented"] = json!(true);
                    self.publish(report)?;
                }
            } else if let [event] = events.as_slice()
                && self.pending.is_none()
            {
                let pointer = context.input(|input| input.pointer.latest_pos());
                let Some(pointer) = pointer.filter(|point| list.contains(*point)) else {
                    return Err(format!(
                        "native wheel pointer {pointer:?} is outside the visible outline {list:?}"
                    ));
                };
                let mut event = event.clone();
                event["pointer_points"] = json!([pointer.x, pointer.y]);
                eprintln!("[outline-egui] frame={} event={event}", self.index);
                self.pending = Some((event, Vec::with_capacity(FRAMES_PER_EVENT)));
            } else if !events.is_empty() {
                return Err("unexpected extra wheel events during the native scroll test".into());
            }
            if let Some((event, frames)) = &mut self.pending {
                frames.push(offsets);
                if frames.len() == FRAMES_PER_EVENT {
                    let report = json!({"event": event, "offsets_and_limits": frames});
                    self.pending = None;
                    let painted = Arc::new(AtomicBool::new(false));
                    self.awaiting_paint = Some((report, painted.clone()));
                    let repaint = context.clone();
                    let index = self.index;
                    context.request_screenshot(move |_| {
                        eprintln!("[outline-paint] frame={index}");
                        painted.store(true, Ordering::Release);
                        repaint.request_repaint();
                    });
                }
            }
        }
        context.request_repaint_after(Duration::from_millis(20));
        Ok(false)
    }

    fn publish(&mut self, data: Value) -> Result<(), String> {
        let path = self
            .directory
            .join(format!("scroll-{:02}.json", self.index));
        let staging = path.with_extension("tmp");
        fs::write(&staging, data.to_string())
            .and_then(|()| fs::rename(staging, path))
            .map_err(|error| format!("could not write native scroll evidence: {error}"))?;
        self.index += 1;
        Ok(())
    }
}
