//! Give macOS the bytes of a disk image over HTTP on the loopback address.
//! Only what `diskimagesiod` sends is understood.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use super::{Source, owner};

/// A request of macOS has a few hundred bytes.
const LONGEST_HEAD: u64 = 16 * 1024;
/// One read of the source.
const PIECE: usize = 1 << 20;
/// macOS opens a second connection only while the first one waits.
const MOST_CONNECTIONS: usize = 64;
/// A connection that sends half a request or takes no bytes ends.
const PATIENCE: Duration = Duration::from_secs(60);

struct Shared {
    source: Arc<dyn Source>,
    address: SocketAddr,
    path: String,
    readers: Mutex<Readers>,
    streams: Mutex<Vec<(u64, TcpStream)>>,
    stopped: AtomicBool,
}

/// Who gets bytes. The address becomes visible to other accounts only once
/// the image is attached, so the readers until then are the right ones.
#[derive(Default)]
struct Readers {
    /// `diskutil`, which looks at the image first.
    helper: Option<u32>,
    known: Vec<u32>,
    attached: bool,
}

impl Readers {
    fn admits(&mut self, process: owner::Process) -> bool {
        if self.known.contains(&process.pid) {
            return process.reader;
        }
        if process.reader && !self.attached {
            self.known.push(process.pid);
            return true;
        }
        self.helper == Some(process.pid)
    }
}

pub(super) struct Server {
    shared: Arc<Shared>,
    listener: Option<thread::JoinHandle<()>>,
}

fn secret() -> io::Result<String> {
    let mut bytes = [0; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

impl Server {
    /// `name` is a part of the address that tells whose image it is.
    pub fn start(source: Arc<dyn Source>, name: &str) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let shared = Arc::new(Shared {
            source,
            address: listener.local_addr()?,
            path: format!("/{name}/{}.img", secret()?),
            readers: Mutex::default(),
            streams: Mutex::default(),
            stopped: AtomicBool::new(false),
        });
        let serving = Arc::clone(&shared);
        let listener = thread::Builder::new()
            .name("archive-volume-server".into())
            .spawn(move || serving.accept(&listener))?;
        Ok(Self {
            shared,
            listener: Some(listener),
        })
    }

    pub fn url(&self) -> String {
        format!("http://{}{}", self.shared.address, self.shared.path)
    }

    /// Let this process read too, until the image is attached.
    pub fn admit(&self, pid: u32) {
        self.shared.readers().helper = Some(pid);
    }

    /// Nobody else can read from now on.
    pub fn attached(&self) {
        let mut readers = self.shared.readers();
        readers.helper = None;
        readers.attached = true;
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        for (_, stream) in self.shared.streams().iter() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        // Wake the listener.
        let _ = TcpStream::connect(self.shared.address);
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

impl Shared {
    fn streams(&self) -> MutexGuard<'_, Vec<(u64, TcpStream)>> {
        self.streams.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn readers(&self) -> MutexGuard<'_, Readers> {
        self.readers.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn accept(self: &Arc<Self>, listener: &TcpListener) {
        for (number, stream) in (0..).zip(listener.incoming()) {
            if self.stopped.load(Ordering::Acquire) {
                return;
            }
            // Out of file descriptors, for example.
            let Ok(stream) = stream else {
                thread::sleep(Duration::from_millis(100));
                continue;
            };
            let mut streams = self.streams();
            if streams.len() >= MOST_CONNECTIONS {
                continue;
            }
            let Ok(second) = stream.try_clone() else {
                continue;
            };
            streams.push((number, second));
            drop(streams);
            let shared = Arc::clone(self);
            let started = thread::Builder::new()
                .name("archive-volume-request".into())
                .spawn(move || {
                    let _done = Connection(&shared, number);
                    let _ = shared.serve(stream);
                });
            if started.is_err() {
                self.streams().retain(|(other, _)| *other != number);
            }
        }
    }

    fn admits(&self, peer: SocketAddr) -> bool {
        let process = owner::of(peer, self.address);
        process.is_some_and(|process| self.readers().admits(process))
    }

    fn serve(&self, mut stream: TcpStream) -> io::Result<()> {
        stream.set_nodelay(true)?;
        if !self.admits(stream.peer_addr()?) {
            return Ok(());
        }
        // An idle volume keeps its connection. Only a started request has to
        // come to its end.
        let mut input = BufReader::new(stream.try_clone()?);
        stream.set_write_timeout(Some(PATIENCE))?;
        loop {
            stream.set_read_timeout(None)?;
            if input.fill_buf()?.is_empty() {
                return Ok(());
            }
            stream.set_read_timeout(Some(PATIENCE))?;
            let mut head = Vec::new();
            loop {
                let left = LONGEST_HEAD - head.len() as u64;
                let count = (&mut input).take(left).read_until(b'\n', &mut head)?;
                if count == 0 {
                    return Ok(());
                }
                if head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let host = self.address.to_string();
            match Request::parse(&head, &host, &self.path, self.source.size()) {
                Ok(request) => self.answer(&mut stream, &request)?,
                Err(status) => {
                    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n")?;
                }
            }
        }
    }

    fn answer(&self, stream: &mut TcpStream, request: &Request) -> io::Result<()> {
        let Range { mut start, end } = request.range;
        // Wait for the first bytes before promising them.
        let mut piece = Vec::new();
        if request.body {
            match self.source.read(start, piece_of(end - start)) {
                Ok(bytes) => piece = bytes,
                Err(_) => {
                    let status = "500 Internal Server Error";
                    return write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
                }
            }
        }
        let mut head = String::from("HTTP/1.1 ");
        if request.partial {
            let last = end - 1;
            let size = self.source.size();
            head += &format!("206 Partial Content\r\nContent-Range: bytes {start}-{last}/{size}");
        } else {
            head += "200 OK";
        }
        head += &format!(
            "\r\nAccept-Ranges: bytes\r\nContent-Type: application/octet-stream\r\n\
             Content-Length: {}\r\n\r\n",
            end - start
        );
        stream.write_all(head.as_bytes())?;
        if !request.body {
            return Ok(());
        }
        loop {
            if piece.is_empty() || piece.len() as u64 > end - start {
                return Err(io::ErrorKind::InvalidData.into());
            }
            stream.write_all(&piece)?;
            start += piece.len() as u64;
            if start == end {
                return Ok(());
            }
            // An error here ends the connection, so the answer is too short.
            piece = self.source.read(start, piece_of(end - start))?;
        }
    }
}

fn piece_of(left: u64) -> usize {
    usize::try_from(left).unwrap_or(usize::MAX).min(PIECE)
}

/// Forgets a connection at its end, and closes the second handle.
struct Connection<'a>(&'a Shared, u64);

impl Drop for Connection<'_> {
    fn drop(&mut self) {
        self.0.streams().retain(|(number, _)| *number != self.1);
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Request {
    body: bool,
    partial: bool,
    range: Range<u64>,
}

impl Request {
    fn parse(head: &[u8], host: &str, path: &str, size: u64) -> Result<Self, &'static str> {
        const BAD: &str = "400 Bad Request";
        let head = std::str::from_utf8(head).map_err(|_| BAD)?;
        let mut lines = head.split("\r\n");
        let mut first = lines.next().ok_or(BAD)?.split(' ');
        let body = match first.next() {
            Some("GET") => true,
            Some("HEAD") => false,
            _ => return Err("405 Method Not Allowed"),
        };
        if first.next() != Some(path) {
            return Err("404 Not Found");
        }
        let mut found = None;
        let mut named = false;
        for line in lines.take_while(|line| !line.is_empty()) {
            let (name, value) = line.split_once(':').ok_or(BAD)?;
            let value = value.trim();
            if name.eq_ignore_ascii_case("host") {
                named = value == host;
            } else if name.eq_ignore_ascii_case("range") {
                found = Some(value);
            }
        }
        // A web page can send requests to this address under another name.
        if !named {
            return Err(BAD);
        }
        let range = match found {
            Some(value) => range(value, size).ok_or("416 Range Not Satisfiable")?,
            None => 0..size,
        };
        Ok(Self {
            body,
            partial: found.is_some(),
            range,
        })
    }
}

fn range(value: &str, size: u64) -> Option<Range<u64>> {
    let (first, last) = value.strip_prefix("bytes=")?.split_once('-')?;
    let range = if first.is_empty() {
        size.saturating_sub(last.parse().ok()?)..size
    } else {
        let end = match last {
            "" => size,
            last => last.parse::<u64>().ok()?.saturating_add(1).min(size),
        };
        first.parse().ok()?..end
    };
    (range.start < range.end).then_some(range)
}

#[cfg(test)]
mod tests;
