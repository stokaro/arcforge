//! The worker's side of a session: the loop that answers the host, and the
//! calls a provider makes while it works. A provider in another language
//! needs only the frames and messages, not this code.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use crate::frame::{self, Decoder, Frame, MAX_DATA, PREAMBLE};
use crate::message::{Class, Entry, Failure, Hello, ToHost, ToWorker};

/// A reader of one or more formats. One instance serves one source.
pub trait Provider {
    /// What the provider is, or why it cannot work here.
    fn hello(&self) -> Result<Hello, Failure>;
    /// List the source with [`Wire::entry`].
    fn open(&mut self, wire: &mut Wire, extension: Option<&str>) -> Result<(), Failure>;
    /// Send `entries`, which rise, each between [`Wire::begin`] and
    /// [`Wire::finish`].
    fn read(&mut self, wire: &mut Wire, entries: &[u64]) -> Result<(), Failure>;
}

/// The output, shared with a module's callbacks.
#[derive(Clone)]
pub struct Outlet {
    output: Arc<Mutex<Box<dyn Write + Send>>>,
    cancel: Arc<AtomicBool>,
}

impl Outlet {
    fn put(&self, bytes: &[u8]) -> Result<(), Failure> {
        let mut output = self.output.lock().unwrap_or_else(PoisonError::into_inner);
        output
            .write_all(bytes)
            .and_then(|()| output.flush())
            .map_err(|error| Failure::new(Class::Io, format!("the host is gone: {error}")))
    }

    pub fn send(&self, message: &ToHost) -> Result<(), Failure> {
        let json = serde_json::to_vec(message)
            .map_err(|error| Failure::new(Class::Internal, error.to_string()))?;
        self.put(&frame::control(&json))
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

enum Received {
    Message(ToWorker),
    Data { stream: u64, bytes: Vec<u8> },
}

/// What a provider may ask of the host.
pub struct Wire {
    outlet: Outlet,
    input: Receiver<Received>,
    length: u64,
    reads: u64,
    batch: Vec<Entry>,
    batch_bytes: usize,
    listed: u64,
    current: Option<(u64, u64)>,
}

/// The longest name, in hexadecimal digits. A batch of entries stays under
/// the limit of one frame with it.
const MAX_NAME_DIGITS: usize = 128 * 1024;

impl Wire {
    pub fn outlet(&self) -> Outlet {
        self.outlet.clone()
    }

    pub fn length(&self) -> u64 {
        self.length
    }

    pub fn check(&self) -> Result<(), Failure> {
        if self.outlet.cancelled() {
            return Err(Failure::new(Class::Cancelled, "the host canceled"));
        }
        Ok(())
    }

    /// Exactly `length` bytes of the source at `offset`.
    pub fn read(&mut self, offset: u64, length: usize) -> Result<Vec<u8>, Failure> {
        let end = offset.checked_add(length as u64);
        if end.is_none_or(|end| end > self.length) {
            return Err(Failure::new(
                Class::InvalidArchive,
                format!(
                    "the archive ends at byte {} and more is needed",
                    self.length
                ),
            ));
        }
        let mut bytes = Vec::with_capacity(length);
        while bytes.len() < length {
            self.check()?;
            let part = (length - bytes.len()).min(MAX_DATA);
            self.reads += 1;
            self.outlet.send(&ToHost::SourceRead {
                read: self.reads,
                offset: offset + bytes.len() as u64,
                length: part as u32,
            })?;
            match self.input.recv() {
                Ok(Received::Data {
                    stream,
                    bytes: more,
                }) if stream == self.reads && more.len() == part => {
                    bytes.extend(more);
                }
                Ok(Received::Message(ToWorker::SourceError { message, .. })) => {
                    return Err(Failure::new(Class::Io, message));
                }
                _ => return Err(Failure::new(Class::Internal, "the host broke the protocol")),
            }
        }
        Ok(bytes)
    }

    /// Add the next entry to the listing.
    pub fn entry(&mut self, entry: Entry) -> Result<(), Failure> {
        self.check()?;
        if entry.name.hex.len() > MAX_NAME_DIGITS {
            return Err(Failure::new(Class::Unsupported, "a name is too long"));
        }
        self.listed += 1;
        self.batch_bytes += entry.name.hex.len() + 256;
        self.batch.push(entry);
        if self.batch_bytes >= MAX_NAME_DIGITS / 2 {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Failure> {
        self.batch_bytes = 0;
        let entries = std::mem::take(&mut self.batch);
        if entries.is_empty() {
            return Ok(());
        }
        self.outlet.send(&ToHost::Entries { entries })
    }

    pub fn begin(&mut self, entry: u64) -> Result<(), Failure> {
        self.check()?;
        self.current = Some((entry, 0));
        self.outlet.send(&ToHost::EntryBegin { entry })
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        for part in bytes.chunks(MAX_DATA) {
            self.check()?;
            let (entry, sent) = self
                .current
                .as_mut()
                .ok_or_else(|| Failure::new(Class::Internal, "data outside an entry"))?;
            self.outlet.put(&frame::data(*entry, *sent, part))?;
            *sent += part.len() as u64;
        }
        Ok(())
    }

    /// End the entry. Its own error does not stop the others; a cancel does.
    pub fn finish(&mut self, result: Result<(), Failure>) -> Result<(), Failure> {
        let (entry, bytes) = self
            .current
            .take()
            .ok_or_else(|| Failure::new(Class::Internal, "no entry to end"))?;
        match result {
            Err(error) if error.class == Class::Cancelled => Err(error),
            result => self.outlet.send(&ToHost::EntryEnd {
                entry,
                bytes,
                error: result.err(),
            }),
        }
    }
}

/// Answer the host until it closes the session. `gone` runs when the host's
/// end of the input closes: a worker's process ends there, so that it never
/// outlives its host.
pub fn serve(
    provider: &mut dyn Provider,
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    gone: impl FnOnce() + Send + 'static,
) -> Result<(), Failure> {
    let cancel = Arc::new(AtomicBool::new(false));
    let outlet = Outlet {
        output: Arc::new(Mutex::new(Box::new(output))),
        cancel: Arc::clone(&cancel),
    };
    let (sender, received) = mpsc::sync_channel(2);
    thread::spawn(move || {
        let _ = listen(input, &cancel, |message| sender.send(message).is_ok());
        gone();
    });
    let mut wire = Wire {
        outlet,
        input: received,
        length: 0,
        reads: 0,
        batch: Vec::new(),
        batch_bytes: 0,
        listed: 0,
        current: None,
    };
    while let Ok(received) = wire.input.recv() {
        let result = match received {
            Received::Message(ToWorker::Hello { protocol, .. }) => {
                wire.outlet.put(PREAMBLE)?;
                match provider.hello() {
                    Ok(hello) if (protocol.min..=protocol.max).contains(&hello.protocol) => {
                        wire.outlet.send(&ToHost::Hello(hello))
                    }
                    Ok(hello) => Err(Failure::new(
                        Class::Incompatible,
                        format!(
                            "the provider speaks protocol version {} and the host {} to {}",
                            hello.protocol, protocol.min, protocol.max
                        ),
                    )),
                    Err(error) => Err(error),
                }
            }
            Received::Message(ToWorker::Open {
                length, extension, ..
            }) => {
                wire.length = length;
                provider
                    .open(&mut wire, extension.as_deref())
                    .and_then(|()| wire.flush())
                    .and_then(|()| {
                        wire.outlet.send(&ToHost::Opened {
                            entries: wire.listed,
                            warnings: Vec::new(),
                        })
                    })
            }
            Received::Message(ToWorker::Read { entries }) => provider
                .read(&mut wire, &entries)
                .and_then(|()| wire.outlet.send(&ToHost::Done)),
            Received::Message(ToWorker::Close) => return Ok(()),
            _ => Err(Failure::new(Class::Internal, "the host broke the protocol")),
        };
        if let Err(error) = result {
            wire.outlet.send(&ToHost::Failed {
                error: error.clone(),
            })?;
            return Err(error);
        }
    }
    Ok(())
}

/// Read the host's frames. A cancel is noted at once, whatever the provider
/// does at that moment.
fn listen(
    mut input: impl Read,
    cancel: &AtomicBool,
    mut pass: impl FnMut(Received) -> bool,
) -> io::Result<()> {
    let mut decoder = Decoder::default();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        while let Some(frame) = decoder
            .frame()
            .map_err(|e| io::Error::other(e.to_string()))?
        {
            let received = match frame {
                Frame::Data { stream, bytes, .. } => Received::Data { stream, bytes },
                Frame::Control(json) => match serde_json::from_slice(&json)? {
                    ToWorker::Cancel => {
                        cancel.store(true, Ordering::Relaxed);
                        continue;
                    }
                    message => Received::Message(message),
                },
            };
            if !pass(received) {
                return Ok(());
            }
        }
        match input.read(&mut chunk)? {
            0 => return Ok(()),
            count => decoder.push(&chunk[..count]),
        }
    }
}
