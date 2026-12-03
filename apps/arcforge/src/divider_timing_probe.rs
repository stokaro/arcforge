use eframe::egui::{Context, Event, Id, RawInput, ViewportId};
use std::cell::RefCell;
use std::fmt::Write;
use std::path::PathBuf;
use std::time::Instant;

thread_local! {
    static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) };
}

struct Trace {
    output: PathBuf,
    origin: Instant,
    events: Vec<String>,
    frames: Vec<String>,
    first_event: Option<Instant>,
    moves: usize,
    previously_down: bool,
}

pub fn input(input: &RawInput) {
    if input.viewport_id != ViewportId::ROOT {
        return;
    }
    TRACE.with_borrow_mut(|current| {
        if current.is_none() {
            let Some(output) = std::env::var_os("ARCFORGE_DIVIDER_TRACE") else {
                return;
            };
            *current = Some(Trace {
                output: output.into(),
                origin: Instant::now(),
                events: Vec::new(),
                frames: Vec::new(),
                first_event: None,
                moves: 0,
                previously_down: false,
            });
        }
        let trace = current.as_mut().unwrap();
        let now = Instant::now();
        for event in &input.events {
            if let Event::PointerMoved(position) = event {
                trace.first_event.get_or_insert(now);
                trace.moves += 1;
                trace.events.push(format!(
                    "input,{:.3},{:.3},,,,,,,,,,,,,,",
                    now.duration_since(trace.origin).as_secs_f64() * 1000.0,
                    position.x
                ));
            }
        }
    });
}

pub fn frame(
    context: &Context,
    started: Instant,
    prepared: Instant,
    laid_out: Instant,
    native_done: Instant,
    divider: f32,
) {
    if context.viewport_id() != ViewportId::ROOT {
        return;
    }
    TRACE.with_borrow_mut(|current| {
        let Some(trace) = current.as_mut() else {
            return;
        };
        let (down, pointer) =
            context.input(|state| (state.pointer.primary_down(), state.pointer.latest_pos()));
        let received = trace.first_event.take().map_or(-1.0, |time| {
            time.duration_since(trace.origin).as_secs_f64() * 1000.0
        });
        let moves = std::mem::take(&mut trace.moves);
        let [visible, widths, rows, tips] = context.data_mut(|data| {
            let id = Id::new("divider-probe-files");
            let values = data.get_temp::<[f64; 4]>(id).unwrap_or_default();
            data.remove::<[f64; 4]>(id);
            values
        });
        let [toolbar, panes, menus, position_writes] = arcforge_platform_macos::divider_probe_shell();
        if down || trace.previously_down {
            trace.frames.push(format!(
                "frame,{:.3},{:.3},{:.3},{received:.3},{moves},{:.3},{:.3},{:.3},{visible:.0},{widths:.3},{rows:.3},{tips:.3},{toolbar:.3},{panes:.3},{menus:.3},{position_writes:.0}",
                started.duration_since(trace.origin).as_secs_f64() * 1000.0,
                pointer.map_or(-1.0, |position| position.x),
                divider,
                prepared.duration_since(started).as_secs_f64() * 1000.0,
                laid_out.duration_since(prepared).as_secs_f64() * 1000.0,
                native_done.duration_since(laid_out).as_secs_f64() * 1000.0,
            ));
        }
        if !down && trace.previously_down && trace.frames.len() > 5 {
            let mut output = String::from(
                "type,clock_ms,pointer_x,divider_x,input_ms,moves,prepare_ms,layout_ms,native_ms,files_rows,files_widths_ms,files_rows_ms,files_tip_ms,appkit_toolbar_ms,appkit_panes_ms,appkit_menus_ms,appkit_position_writes\n",
            );
            for line in trace.events.iter().chain(&trace.frames) {
                let _ = writeln!(output, "{line}");
            }
            if let Err(error) = std::fs::write(&trace.output, output) {
                eprintln!("Could not save divider frame timing: {error}");
            }
            trace.events.clear();
            trace.frames.clear();
        }
        trace.previously_down = down;
    });
}
