use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const HELPER_DEADLINE: Duration = Duration::from_secs(2);

/// Premultiplied RGBA artwork from the GTK icon theme.
pub struct FileTypeIcon {
    pub rgba: Vec<u8>,
    /// A white alpha mask that takes the row's foreground when painted.
    pub symbolic: bool,
}

/// Retrieve the GTK helper's bounded icon bitmap on the caller's worker.
pub fn file_type_icon(helper: &Path, extension: Option<&str>, pixels: u16) -> Option<FileTypeIcon> {
    if !(8..=64).contains(&pixels) {
        return None;
    }
    let mut command = Command::new(helper);
    command.arg("--file-type-icon").arg(pixels.to_string());
    if let Some(extension) = extension {
        command.arg(extension);
    }
    let size = usize::from(pixels).pow(2) * 4 + 1;
    let packet = read_helper(&mut command, size, HELPER_DEADLINE)?;
    decode_icon(packet)
}

fn decode_icon(mut packet: Vec<u8>) -> Option<FileTypeIcon> {
    let symbolic = match *packet.first()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    packet.remove(0);
    Some(FileTypeIcon {
        rgba: packet,
        symbolic,
    })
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
    fn the_helper_marks_only_symbolic_artwork_as_a_foreground_mask() {
        let rgba = [128, 128, 128, 128];
        for (marker, symbolic) in [(0, false), (1, true)] {
            let packet = [&[marker], rgba.as_slice()].concat();
            let icon = decode_icon(packet).unwrap();
            assert_eq!(icon.rgba, rgba);
            assert_eq!(icon.symbolic, symbolic);
        }
        assert!(decode_icon([&[2], rgba.as_slice()].concat()).is_none());
    }

    #[test]
    fn a_helper_must_return_the_exact_pixel_count_and_exit() {
        let run =
            |program, limit| read_helper(Command::new("/bin/sh").args(["-c", program]), 4, limit);
        // Long enough for a shell to start on a busy machine.
        let ample = Duration::from_secs(30);
        assert_eq!(run("printf 'rgba'", ample), Some(b"rgba".to_vec()));
        assert_eq!(run("printf 'long output'", ample), None);
        let limit = Duration::from_millis(300);
        let started = Instant::now();
        assert_eq!(
            run("printf 'rgba'; exec 1>&-; exec /bin/sleep 10", limit),
            None
        );
        assert!(started.elapsed() >= limit);
    }
}
