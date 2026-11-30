use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const HELPER_DEADLINE: Duration = Duration::from_secs(2);

/// Retrieve the GTK helper's bounded icon bitmap on the caller's worker.
pub fn file_type_icon(helper: &Path, extension: Option<&str>, pixels: u16) -> Option<Vec<u8>> {
    if !(8..=64).contains(&pixels) {
        return None;
    }
    let mut command = Command::new(helper);
    command.arg("--file-type-icon").arg(pixels.to_string());
    if let Some(extension) = extension {
        command.arg(extension);
    }
    let size = usize::from(pixels).pow(2) * 4;
    read_helper(&mut command, size, HELPER_DEADLINE)
}

fn read_helper(command: &mut Command, size: usize, timeout: Duration) -> Option<Vec<u8>> {
    let (reader, writer) = UnixStream::pair().ok()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(writer)))
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Command retains its own descriptor for possible reuse after spawn.
    // Close it so the reader can observe EOF from the actual helper.
    command.stdout(Stdio::null());
    let result = collect_icon(&mut child, reader, size, Instant::now() + timeout);
    if result.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn collect_icon(
    child: &mut Child,
    mut reader: UnixStream,
    size: usize,
    deadline: Instant,
) -> Option<Vec<u8>> {
    let mut rgba = vec![0; size + 1];
    let mut received = 0;
    while received < rgba.len() {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        reader.set_read_timeout(Some(remaining)).ok()?;
        let bytes = reader.read(&mut rgba[received..]).ok()?;
        if bytes == 0 {
            break;
        }
        received += bytes;
    }
    if received != size {
        return None;
    }
    rgba.truncate(size);
    loop {
        if let Some(status) = child.try_wait().ok()? {
            return status.success().then_some(rgba);
        }
        let remaining = deadline.checked_duration_since(Instant::now())?;
        std::thread::sleep(remaining.min(Duration::from_millis(5)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_must_return_the_exact_pixel_count_and_exit() {
        let run = |program| {
            read_helper(
                Command::new("/bin/sh").args(["-c", program]),
                4,
                Duration::from_millis(300),
            )
        };
        assert_eq!(run("printf 'rgba'"), Some(b"rgba".to_vec()));
        assert_eq!(run("printf 'long output'"), None);
        let started = Instant::now();
        assert_eq!(run("printf 'rgba'; exec 1>&-; exec /bin/sleep 10"), None);
        assert!(started.elapsed() >= Duration::from_millis(300));
    }
}
