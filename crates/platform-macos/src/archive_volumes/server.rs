//! Give macOS the bytes of a disk image over HTTP on the loopback address.
//! Only what `diskimagesiod` sends is understood.
//!
//! macOS gives up on an answer after a minute, but a file late in a large
//! archive can take longer. So a request that takes long is sent back to the
//! same address, while the read goes on and waits for the next request. macOS
//! does this 20 times, which is about ten minutes.

use std::io::{self, BufRead, BufReader, Read as _, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use super::{Source, owner};

/// A request of macOS has a few hundred bytes.
const LONGEST_HEAD: u64 = 16 * 1024;
/// One read of the source.
const PIECE: usize = 1 << 20;
/// macOS opens a second connection only while the first one waits.
const MOST_CONNECTIONS: usize = 64;
/// A connection that sends half a request or takes no bytes ends.
const PATIENCE: Duration = Duration::from_secs(60);
/// macOS drops a request after 30 seconds without an answer.
const LONGEST_ANSWER: Duration = Duration::from_secs(27);
/// Data that nobody came back for goes after this time.
const LONGEST_VISIT: Duration = Duration::from_secs(120);

struct Shared {
    source: Arc<dyn Source>,
    address: SocketAddr,
    path: String,
    readers: Mutex<Readers>,
    streams: Mutex<Vec<(u64, TcpStream)>>,
    reads: Mutex<Vec<Arc<Read>>>,
    longest_answer: Duration,
    stopped: AtomicBool,
}

/// One read of the source. Several requests can wait for it, one after
/// another or at the same time.
struct Read {
    start: u64,
    length: usize,
    /// When a request last asked for it.
    asked: Mutex<Instant>,
    result: Mutex<Option<Result<Arc<Vec<u8>>, ()>>>,
    ready: Condvar,
}

/// Who gets bytes. Other accounts can see the address as soon as `diskutil`
/// runs with it. Each image has a reader of its own. If a foreign one comes
/// first, ours is refused and the image is not attached.
#[derive(Default)]
struct Readers {
    /// `diskutil`, which looks at the image first.
    helper: Option<u32>,
    reader: Option<u32>,
    attached: bool,
}

impl Readers {
    fn admits(&mut self, process: owner::Process) -> bool {
        if process.reader && !self.attached {
            self.reader.get_or_insert(process.pid);
        }
        let known = if process.reader {
            self.reader
        } else {
            self.helper
        };
        known == Some(process.pid)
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
        Self::start_with(source, name, LONGEST_ANSWER)
    }

    fn start_with(
        source: Arc<dyn Source>,
        name: &str,
        longest_answer: Duration,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let shared = Arc::new(Shared {
            source,
            address: listener.local_addr()?,
            path: format!("/{name}/{}.img", secret()?),
            readers: Mutex::default(),
            streams: Mutex::default(),
            reads: Mutex::default(),
            longest_answer,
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
        lock(&self.streams)
    }

    fn readers(&self) -> MutexGuard<'_, Readers> {
        lock(&self.readers)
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

    fn serve(self: &Arc<Self>, mut stream: TcpStream) -> io::Result<()> {
        // The first request waits while the tools look for its sender.
        let mut accepted = Some(Instant::now());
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
            let asked = accepted.take().unwrap_or_else(Instant::now);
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
                Ok(request) => {
                    if !self.answer(&mut stream, &request, asked)? {
                        return Ok(());
                    }
                }
                Err(status) => {
                    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n")?;
                }
            }
        }
    }

    /// Read a piece of the source, or give None if it takes longer than a
    /// request from `asked` can wait. The read goes on for the next request.
    fn read(
        self: &Arc<Self>,
        start: u64,
        length: usize,
        asked: Instant,
    ) -> Option<Result<Arc<Vec<u8>>, ()>> {
        let mut reads = lock(&self.reads);
        reads.retain(|read| {
            lock(&read.result).is_none() || lock(&read.asked).elapsed() < LONGEST_VISIT
        });
        let known = |read: &&Arc<Read>| read.start == start && read.length == length;
        let read = match reads.iter().find(known) {
            Some(read) => Arc::clone(read),
            None => {
                let read = Arc::new(Read {
                    start,
                    length,
                    asked: Mutex::new(Instant::now()),
                    result: Mutex::default(),
                    ready: Condvar::new(),
                });
                let (source, output) = (Arc::clone(&self.source), Arc::clone(&read));
                let started = thread::Builder::new()
                    .name("archive-volume-read".into())
                    .spawn(move || {
                        // A defect in a decoder must not keep macOS waiting.
                        let read = AssertUnwindSafe(|| source.read(start, length));
                        let bytes = catch_unwind(read).ok().and_then(Result::ok);
                        *lock(&output.result) = Some(bytes.map(Arc::new).ok_or(()));
                        output.ready.notify_all();
                    });
                if started.is_err() {
                    return Some(Err(()));
                }
                reads.push(Arc::clone(&read));
                read
            }
        };
        *lock(&read.asked) = Instant::now();
        drop(reads);
        let left = self.longest_answer.saturating_sub(asked.elapsed());
        let result = {
            let result = lock(&read.result);
            let (result, _) = read
                .ready
                .wait_timeout_while(result, left, |result| result.is_none())
                .unwrap_or_else(|e| e.into_inner());
            result.clone()
        };
        // The list is always locked before a result, never after it.
        if result.is_some() {
            lock(&self.reads).retain(|other| !Arc::ptr_eq(other, &read));
        }
        result
    }

    /// Return whether the connection takes another request.
    fn answer(
        self: &Arc<Self>,
        stream: &mut TcpStream,
        request: &Request,
        asked: Instant,
    ) -> io::Result<bool> {
        let Range { mut start, end } = request.range;
        // Wait for the first bytes before promising them.
        let mut piece = Arc::default();
        if request.body {
            match self.read(start, piece_of(end - start), asked) {
                Some(Ok(bytes)) => piece = bytes,
                Some(Err(())) => {
                    let status = "500 Internal Server Error";
                    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n")?;
                    return Ok(true);
                }
                None => {
                    let next = request.visit + 1;
                    write!(
                        stream,
                        "HTTP/1.1 307 Temporary Redirect\r\nLocation: {}?{next}\r\n\
                         Content-Length: 0\r\n\r\n",
                        self.path
                    )?;
                    return Ok(true);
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
            return Ok(true);
        }
        loop {
            if piece.is_empty() || piece.len() as u64 > end - start {
                return Err(io::ErrorKind::InvalidData.into());
            }
            stream.write_all(&piece)?;
            start += piece.len() as u64;
            if start == end {
                return Ok(true);
            }
            // It is too late to send the request back, but macOS asks for one
            // piece at a time. After an error here the answer is too short.
            piece = loop {
                match self.read(start, piece_of(end - start), Instant::now()) {
                    Some(Ok(bytes)) => break bytes,
                    None if !self.stopped.load(Ordering::Acquire) => {}
                    _ => return Ok(false),
                }
            };
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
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
    /// How many times it was sent back here already.
    visit: u64,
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
        let target = first.next().and_then(|target| target.strip_prefix(path));
        let visit = match target.ok_or("404 Not Found")? {
            "" => 0,
            query => {
                let count = query.strip_prefix('?').and_then(|count| count.parse().ok());
                count.ok_or("404 Not Found")?
            }
        };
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
            visit,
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
