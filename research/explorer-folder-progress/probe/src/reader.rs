use std::fs::OpenOptions;
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, ReadFile};
use windows::Win32::System::IO::{
    CancelIoEx, CancelSynchronousIo, GetOverlappedResult, OVERLAPPED,
};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcess, GetCurrentThread};

use crate::{Any, ms};

pub fn peak() -> u64 {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    let mut info = PROCESS_MEMORY_COUNTERS::default();
    // SAFETY: a live output of the stated size.
    unsafe {
        let _ = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut info, size_of_val(&info) as u32);
    }
    info.PeakWorkingSetSize as u64
}

pub fn list(path: &Path) -> Any<Value> {
    let started = Instant::now();
    let mut rows = std::fs::read_dir(path)?;
    let first = rows.next().transpose()?.map(|_| ms(started));
    let mut count = usize::from(first.is_some());
    for row in rows {
        row?;
        count += 1;
    }
    Ok(json!({"rows": count, "first_ms": first, "ms": ms(started)}))
}

/// The raw result of the first directory query.
pub fn find(path: &Path) -> Any<Value> {
    use windows::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};
    let name = crate::provider::wide(&path.join("*"));
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: a terminated pattern and a live output record.
    let result = unsafe {
        FindFirstFileW(windows::core::PCWSTR(name.as_ptr()), &mut data).inspect(|h| {
            let _ = FindClose(*h);
        })
    };
    let exists = std::fs::exists(path.join("Folder 00001"));
    Ok(json!({"find": format!("{result:?}"), "known_child": format!("{exists:?}")}))
}

pub fn walk(path: &Path) -> Any<Value> {
    let started = Instant::now();
    let mut todo = vec![path.to_owned()];
    let (mut files, mut folders) = (0, 0);
    while let Some(path) = todo.pop() {
        for row in std::fs::read_dir(path)? {
            let row = row?;
            if row.file_type()?.is_dir() {
                folders += 1;
                todo.push(row.path());
            } else {
                files += 1;
            }
        }
    }
    Ok(json!({"files": files, "folders": folders, "ms": ms(started)}))
}

pub fn write(folder: &Path) -> Any<Value> {
    let file = std::fs::write(folder.join("New.txt"), b"x");
    let inner = std::fs::create_dir(folder.join("New"));
    Ok(json!({"file": format!("{file:?}"), "folder": format!("{inner:?}")}))
}

fn thread_handle() -> OwnedHandle {
    let mut copy = HANDLE::default();
    // SAFETY: duplicate this thread's pseudo handle into this process.
    unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            GetCurrentThread(),
            GetCurrentProcess(),
            &mut copy,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
        .expect("thread handle");
        OwnedHandle::from_raw_handle(copy.0)
    }
}

/// Read a whole file. Cancel the blocked call after the given delay.
pub fn read(path: &Path, cancel_ms: u64) -> Any<Value> {
    let started = Instant::now();
    let (tx, rx) = std::sync::mpsc::channel();
    let path = path.to_owned();
    let worker = std::thread::spawn(move || {
        let _ = tx.send(thread_handle());
        let mut bytes = Vec::new();
        let result = std::fs::File::open(&path).and_then(|mut file| file.read_to_end(&mut bytes));
        let good = bytes
            .iter()
            .enumerate()
            .all(|(n, b)| *b == crate::provider::byte(n as u64));
        (result.map_err(|e| (e.raw_os_error(), e.to_string())), good)
    });
    let handle = rx.recv()?;
    if cancel_ms > 0 {
        std::thread::sleep(Duration::from_millis(cancel_ms));
        // SAFETY: a live handle of a thread blocked in a file call.
        let sent = unsafe { CancelSynchronousIo(HANDLE(handle.as_raw_handle())) };
        let (result, good) = worker.join().expect("reader");
        return Ok(
            json!({"cancel": format!("{sent:?}"), "result": format!("{result:?}"), "content": good, "ms": ms(started)}),
        );
    }
    let (result, good) = worker.join().expect("reader");
    Ok(json!({"result": format!("{result:?}"), "content": good, "ms": ms(started)}))
}

/// Read a large file in order and check every byte.
pub fn scan(path: &Path) -> Any<Value> {
    let started = Instant::now();
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0; 1 << 20];
    let (mut at, mut good, mut first) = (0u64, true, None);
    let result = loop {
        match file.read(&mut buffer) {
            Ok(0) => break Ok(()),
            Ok(count) => {
                first.get_or_insert_with(|| ms(started));
                good &= buffer[..count]
                    .iter()
                    .enumerate()
                    .all(|(n, b)| *b == crate::provider::byte(at + n as u64));
                at += count as u64;
            }
            Err(error) => break Err(error),
        }
    };
    Ok(
        json!({"result": format!("{result:?}"), "bytes": at, "content": good, "first_ms": first, "ms": ms(started)}),
    )
}

/// Read only the first bytes.
pub fn head(path: &Path, norecall: bool) -> Any<Value> {
    let started = Instant::now();
    let mut buffer = [0; 4096];
    let flags = if norecall {
        windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_NO_RECALL.0
    } else {
        0
    };
    let result = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)
        .and_then(|mut file| file.read(&mut buffer));
    let wrong = (0..4096)
        .filter(|&n| buffer[n] != crate::provider::byte(n as u64))
        .count();
    Ok(json!({"result": format!("{result:?}"), "wrong": wrong, "ms": ms(started)}))
}

/// Two overlapping requests for one handle. Cancel only the first.
pub fn ranges(path: &Path) -> Any<Value> {
    let started = Instant::now();
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OVERLAPPED.0)
        .open(path)?;
    let handle = HANDLE(file.as_raw_handle());
    let mut buffers = [vec![0u8; 65536], vec![0u8; 65536]];
    let mut requests = [OVERLAPPED::default(), OVERLAPPED::default()];
    for (n, request) in requests.iter_mut().enumerate() {
        // SAFETY: events, buffers and requests live until the results below.
        unsafe {
            request.hEvent = CreateEventW(None, true, false, None)?;
            request.Anonymous.Anonymous.Offset = n as u32 * 2 * 1024 * 1024;
            let _ = ReadFile(handle, Some(&mut buffers[n]), None, Some(request));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    // SAFETY: cancel the first live request only.
    let canceled = unsafe { CancelIoEx(handle, Some(&requests[0])) };
    let mut results = Vec::new();
    for request in &requests {
        let mut count = 0;
        // SAFETY: wait for the request before its storage goes away.
        let result = unsafe { GetOverlappedResult(handle, request, &mut count, true) };
        results.push(json!({"result": format!("{result:?}"), "bytes": count, "ms": ms(started)}));
    }
    Ok(json!({"cancel": format!("{canceled:?}"), "results": results}))
}

/// Many files at once. Then give up on the last one alone.
pub fn crowd(folder: &Path, count: usize) -> Any<Value> {
    let started = Instant::now();
    let barrier = Arc::new(Barrier::new(count + 1));
    let (tx, rx) = std::sync::mpsc::channel();
    let threads: Vec<_> = (0..count)
        .map(|n| {
            let path = folder.join(format!("Crowd {n:03}.bin"));
            let (barrier, tx) = (barrier.clone(), tx.clone());
            std::thread::spawn(move || {
                if n + 1 == count {
                    let _ = tx.send(thread_handle());
                }
                barrier.wait();
                let begun = Instant::now();
                (
                    std::fs::read(path)
                        .map(|b| b.len())
                        .map_err(|e| e.raw_os_error()),
                    ms(begun),
                )
            })
        })
        .collect();
    let last = rx.recv()?;
    barrier.wait();
    std::thread::sleep(Duration::from_secs(2));
    // SAFETY: a live handle of the reader thread.
    let sent = unsafe { CancelSynchronousIo(HANDLE(last.as_raw_handle())) };
    let results: Vec<_> = threads
        .into_iter()
        .map(|t| t.join().expect("thread"))
        .collect();
    let failed = results.iter().filter(|(r, _)| r.is_err()).count();
    let slowest = results.iter().map(|(_, t)| *t).fold(0.0, f64::max);
    Ok(
        json!({"files": count, "failed": failed, "last": format!("{:?}", results[count - 1]), "slowest_ms": slowest, "cancel": format!("{sent:?}"), "ms": ms(started)}),
    )
}
