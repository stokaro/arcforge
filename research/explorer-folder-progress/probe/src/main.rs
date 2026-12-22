//! Facts about the Cloud Files platform that its documentation leaves
//! open. No ArcForge code: a synthetic provider and separate readers.

mod provider;
mod reader;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use provider::{Layout, Provider, Rules};
use serde_json::{Value, json};

pub type Any<T> = Result<T, Box<dyn std::error::Error>>;

pub fn ms(from: Instant) -> f64 {
    (from.elapsed().as_secs_f64() * 10_000.0).round() / 10.0
}

fn child(args: &[&str]) -> std::io::Result<Child> {
    Command::new(std::env::current_exe()?)
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
}

fn finish(child: Child) -> Value {
    let output = child.wait_with_output().expect("reader");
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| json!({"exit": output.status.to_string()}))
}

fn free(path: &Path) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    // SAFETY: a terminated path and a live output.
    let _ = unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            windows::core::PCWSTR(name.as_ptr()),
            None,
            None,
            Some(&mut bytes),
        )
    };
    bytes
}

/// One listing presentation. The reader is another process.
fn populate(
    base: &Path,
    layout: &str,
    count: u64,
    demand: bool,
    batch: usize,
    threads: usize,
) -> Any<Value> {
    let layout_kind = Layout::parse(layout, count);
    let before = free(base);
    let started = Instant::now();
    let provider = Provider::start(
        base,
        layout_kind,
        Rules {
            demand,
            batch,
            blocking: false,
            threads,
            refuse: 0,
        },
    )?;
    let connected = ms(started);
    let view = provider.publish_top()?;
    if !demand {
        provider.publish_all(&view)?;
    }
    let published = ms(started);
    let text = view.to_string_lossy().into_owned();
    let top = finish(child(&["list", &text])?);
    let usable = ms(started);
    let again = finish(child(&["list", &text])?);
    let inner = if layout == "nested" {
        finish(child(&[
            "list",
            &view.join("Folder 00500").to_string_lossy(),
        ])?)
    } else {
        Value::Null
    };
    let walked = Instant::now();
    let walk = if layout == "nested" {
        finish(child(&["walk", &text])?)
    } else {
        Value::Null
    };
    let walk_ms = ms(walked);
    let used = before.saturating_sub(free(base));
    let events = provider.events();
    let callbacks = events
        .iter()
        .filter(|e| e["event"] == "placeholders")
        .count();
    let slow: Vec<_> = events
        .iter()
        .filter(|e| e["event"] == "placeholders")
        .take(3)
        .cloned()
        .collect();
    let first_batch = provider.first_batch();
    let closing = Instant::now();
    let closed = provider.stop();
    Ok(json!({
        "layout": layout, "count": count, "demand": demand, "batch": batch, "threads": threads, "first_batch_ms": first_batch,
        "connected_ms": connected, "published_ms": published, "usable_ms": usable,
        "first_list": top, "second_list": again, "inner_list": inner,
        "walk": walk, "walk_ms": walk_ms, "placeholder_callbacks": callbacks, "first_callbacks": slow,
        "disk_bytes": used, "peak_working_set": reader::peak(),
        "close": closed.err().map(|e| e.to_string()), "close_ms": ms(closing),
    }))
}

/// What another program sees when the provider cannot fill a folder.
fn refuse(base: &Path) -> Any<Value> {
    let mut out = json!({});
    for refuse in 1..=2 {
        let provider = Provider::start(
            base,
            Layout::parse("nested", 1000),
            Rules {
                demand: true,
                batch: 1024,
                blocking: false,
                threads: 1,
                refuse,
            },
        )?;
        let view = provider.publish_top()?;
        let first = finish(child(&["find", &view.to_string_lossy()])?);
        let again = finish(child(&["find", &view.to_string_lossy()])?);
        let state = provider.state(&view)?;
        out[refuse.to_string()] = json!({"first": first, "again": again, "state": state, "events": provider.events(), "close": provider.stop().err().map(|e| e.to_string())});
    }
    Ok(out)
}

/// Enumerate and delete folders the platform has not filled yet, from
/// the provider's own process and from another one. Check access rights.
fn empty(base: &Path) -> Any<Value> {
    let provider = Provider::start(
        base,
        Layout::parse("nested", 1000),
        Rules {
            demand: true,
            batch: 1024,
            blocking: false,
            threads: 1,
            refuse: 0,
        },
    )?;
    let view = provider.publish_top()?;
    provider.lock(&view)?;
    let rows = finish(child(&["list", &view.to_string_lossy()])?);
    let state = |n: u32| provider.state(&view.join(format!("Folder {n:05}")));
    let before = state(1)?;
    let own = std::fs::read_dir(view.join("Folder 00001")).map(|rows| rows.count());
    let after = state(1)?;
    let outside = finish(child(&[
        "list",
        &view.join("Folder 00002").to_string_lossy(),
    ])?);
    let filled = state(2)?;
    let refused = finish(child(&[
        "write",
        &view.join("Folder 00002").to_string_lossy(),
    ])?);
    let read = finish(child(&[
        "read",
        &view
            .join("Folder 00002")
            .join("File 0000000.txt")
            .to_string_lossy(),
        "0",
    ])?);
    provider.unlock(&view.join("Folder 00003"))?;
    let removed = std::fs::remove_dir(view.join("Folder 00003"));
    let events = provider.events();
    provider.detach();
    let detached_own = std::fs::read_dir(view.join("Folder 00004")).map(|rows| rows.count());
    let detached = finish(child(&[
        "list",
        &view.join("Folder 00005").to_string_lossy(),
    ])?);
    let result = json!({
        "top": rows, "state_before": before, "own_listing": format!("{own:?}"), "state_after_own": after,
        "outside": outside, "state_filled": filled, "write": refused, "read": read,
        "remove_unfilled": format!("{removed:?}"),
        "events": events,
        "detached_own": format!("{detached_own:?}"), "detached_outside": detached,
        "detached_events": provider.events(),
        "close": provider.stop().err().map(|e| e.to_string()),
    });
    Ok(result)
}

fn reads(base: &Path, scenario: &str) -> Any<Value> {
    let blocking = scenario == "crowd-blocking";
    let provider = Provider::start(
        base,
        Layout::Reads,
        Rules {
            demand: false,
            batch: 1024,
            blocking,
            threads: 1,
            refuse: 0,
        },
    )?;
    let view = provider.publish_top()?;
    provider.publish_all(&view)?;
    let file = |name: &str| view.join(name).to_string_lossy().into_owned();
    let pause = |seconds: f64| std::thread::sleep(Duration::from_secs_f64(seconds));
    let mut out = json!({});
    match scenario {
        // The reader gives up. The provider stops, answers with a
        // failure, or finishes regardless. Read again in every case.
        "cancel" => {
            for name in ["Stop.bin", "Fail.bin", "Late.bin"] {
                let first = finish(child(&["read", &file(name), "1000"])?);
                let second = finish(child(&["read", &file(name), "0"])?);
                out[name] = json!({"canceled": first, "again": second});
            }
        }
        "kill" => {
            let mut one = child(&["read", &file("Stop.bin"), "0"])?;
            pause(1.0);
            one.kill()?;
            one.wait()?;
            pause(1.0);
            out["again"] = finish(child(&["read", &file("Stop.bin"), "0"])?);
        }
        "shared" => {
            let mut one = child(&["read", &file("Stop.bin"), "0"])?;
            pause(0.7);
            let two = child(&["read", &file("Stop.bin"), "0"])?;
            pause(0.7);
            one.kill()?;
            one.wait()?;
            out["survivor"] = finish(two);
        }
        "ranges" => {
            out["ranges"] = finish(child(&["ranges", &file("Stop.bin")])?);
        }
        "crowd-blocking" | "crowd-async" => {
            out["crowd"] = finish(child(&["crowd", &view.to_string_lossy(), "120"])?);
        }
        "silent" => {
            out["silent"] = finish(child(&["read", &file("Silent.bin"), "0"])?);
        }
        "steady" => {
            out["steady"] = finish(child(&["read", &file("Steady.bin"), "0"])?);
        }
        "huge" => {
            out["huge"] = finish(child(&["scan", &file("Huge.bin")])?);
            out["present"] = provider.present(&view.join("Huge.bin"))?;
        }
        // Give up in the middle, then read again.
        "resume" => {
            let path = view.join("Resume.bin");
            out["canceled"] = finish(child(&["read", &file("Resume.bin"), "1200"])?);
            out["present"] = provider.present(&path)?;
            out["head"] = finish(child(&["head", &file("Resume.bin"), "norecall"])?);
            out["again"] = finish(child(&["read", &file("Resume.bin"), "0"])?);
        }
        // The last piece fails twice. Can a program read the first ones?
        "tail" => {
            for name in ["Tail.bin", "Odd.bin"] {
                let path = view.join(name);
                let mut row = json!({});
                row["first"] = finish(child(&["head", &file(name), "plain"])?);
                row["present"] = provider.present(&path)?;
                row["norecall"] = finish(child(&["head", &file(name), "norecall"])?);
                row["second"] = finish(child(&["head", &file(name), "plain"])?);
                row["third"] = finish(child(&["read", &file(name), "0"])?);
                out[name] = row;
            }
        }
        // The first attempt sent wrong bytes. Start again in the second.
        "restart" => {
            let path = view.join("Restart.bin");
            out["first"] = finish(child(&["head", &file("Restart.bin"), "plain"])?);
            out["present"] = provider.present(&path)?;
            out["second"] = finish(child(&["read", &file("Restart.bin"), "0"])?);
            out["present again"] = provider.present(&path)?;
            out["third"] = finish(child(&["read", &file("Restart.bin"), "0"])?);
        }
        "dehydrate" => {
            let path = view.join("Dehydrate.bin");
            out["first"] = finish(child(&["head", &file("Dehydrate.bin"), "plain"])?);
            out["present"] = provider.present(&path)?;
            out["dehydrate"] = provider.dehydrate(&path).into();
            out["present again"] = provider.present(&path)?;
            out["second"] = finish(child(&["read", &file("Dehydrate.bin"), "0"])?);
        }
        // Another program reads the start while the rest is on its way.
        "during" => {
            let one = child(&["read", &file("During.bin"), "0"])?;
            pause(1.0);
            out["head"] = finish(child(&["head", &file("During.bin"), "plain"])?);
            out["whole"] = finish(one);
        }
        _ => return Err("scenario".into()),
    }
    pause(0.5);
    out["events"] = provider.events().into();
    out["close"] = json!(provider.stop().err().map(|e| e.to_string()));
    Ok(out)
}

fn main() -> Any<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let part: Vec<&str> = args.iter().map(String::as_str).collect();
    let started = Instant::now();
    let mut value = match part.as_slice() {
        ["populate", base, layout, count, mode, batch, threads] => populate(
            Path::new(base),
            layout,
            count.parse()?,
            *mode == "demand",
            batch.parse()?,
            threads.parse()?,
        ),
        ["empty", base] => empty(Path::new(base)),
        ["refuse", base] => refuse(Path::new(base)),
        ["reads", base, scenario] => reads(Path::new(base), scenario),
        ["list", path] => reader::list(&PathBuf::from(path)),
        ["find", path] => reader::find(Path::new(path)),
        ["walk", path] => reader::walk(&PathBuf::from(path)),
        ["write", path] => reader::write(&PathBuf::from(path)),
        ["read", path, cancel] => reader::read(Path::new(path), cancel.parse()?),
        ["scan", path] => reader::scan(Path::new(path)),
        ["head", path, how] => reader::head(Path::new(path), *how == "norecall"),
        ["ranges", path] => reader::ranges(Path::new(path)),
        ["crowd", path, count] => reader::crowd(Path::new(path), count.parse()?),
        _ => Err("usage".into()),
    }
    .unwrap_or_else(|e| json!({"failed": e.to_string()}));
    value["total_ms"] = json!(ms(started));
    println!("{value}");
    Ok(())
}
