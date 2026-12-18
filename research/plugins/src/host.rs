//! The host's side of a session. It owns the source, the limits and the
//! output, and checks every message against what it asked for. Anything out
//! of place ends the session: a listing is returned whole or not at all.

use std::io;

use serde::Serialize;

use crate::frame::{self, Decoder, Frame, FrameError, MAX_DATA};
use crate::manifest::Expected;
use crate::message::{
    Class, Entry, Failure, Hello, Kind, NameEncoding, Operation, PROTOCOL, ToHost, ToWorker,
};
use crate::{Crc32, from_hex};

/// A worker's pipes, with the waiting, cancellation and time limit of the
/// process behind them.
pub trait Link {
    /// Append what the worker sent next. `false` at the end of its output.
    fn receive(&mut self, bytes: &mut Vec<u8>) -> Result<bool, Fault>;
    fn send(&mut self, bytes: Vec<u8>) -> Result<(), Fault>;
    /// Whether the host asked the worker to stop.
    fn cancelled(&self) -> bool {
        false
    }
    /// How the worker ended, once its output did.
    fn ended(&mut self) -> Fault {
        Fault::Ended {
            status: None,
            diagnostics: String::new(),
        }
    }
}

/// Why a session is over. An error of one entry is not a fault.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum Fault {
    /// The worker did not start.
    NotStarted(String),
    /// Refused before it got the source.
    Incompatible(String),
    /// The worker broke the protocol.
    Protocol(String),
    /// The worker's process ended, by itself or through its module.
    Ended {
        status: Option<u32>,
        diagnostics: String,
    },
    LimitExceeded(String),
    /// `forced` when the worker did not stop by itself.
    Cancelled {
        forced: bool,
    },
    /// The worker reported that the request failed.
    Failed(Failure),
    /// The host's own source, output or pipe failed.
    Io(String),
}

impl From<FrameError> for Fault {
    fn from(error: FrameError) -> Self {
        Self::Protocol(error.to_string())
    }
}

/// The source, authorized and opened by the host.
pub trait Source {
    fn length(&self) -> u64;
    fn read_at(&mut self, offset: u64, length: usize) -> io::Result<Vec<u8>>;
}

impl Source for &[u8] {
    fn length(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&mut self, offset: u64, length: usize) -> io::Result<Vec<u8>> {
        let start = usize::try_from(offset).map_err(io::Error::other)?;
        Ok(self[start..start + length].to_vec())
    }
}

/// Where the host puts an entry's bytes: the shared placement code in the
/// product. The worker learns nothing about it.
pub trait Sink {
    fn write(&mut self, entry: &Entry, bytes: &[u8]) -> io::Result<()>;
}

#[derive(Clone, Debug)]
pub struct Limits {
    pub entries: u64,
    /// Of one name, in its raw form.
    pub name_bytes: usize,
    /// Of every control message of a listing.
    pub metadata_bytes: u64,
    /// Bytes the worker may read from the source, repeated reads included.
    pub source_bytes: u64,
    pub entry_bytes: u64,
    pub output_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            entries: 1_000_000,
            name_bytes: 64 * 1024,
            metadata_bytes: 512 << 20,
            source_bytes: 1 << 40,
            entry_bytes: 1 << 40,
            output_bytes: 1 << 40,
        }
    }
}

/// What the host knows about an entry it read.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Outcome {
    pub entry: u64,
    pub bytes: u64,
    pub crc32: u32,
    pub state: State,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum State {
    /// The host's CRC-32 equals the one in the listing.
    Verified,
    /// The listing has no checksum.
    Unverified,
    Failed(Failure),
}

pub struct Session<L> {
    link: L,
    decoder: Decoder,
    incoming: Vec<u8>,
    limits: Limits,
    hello: Hello,
    entries: Vec<Entry>,
    source_read: u64,
    last_read: Option<u64>,
    output: u64,
    over: bool,
}

impl<L: Link> Session<L> {
    /// Agree on a version and check that the worker is what the host's
    /// record says. The worker has not seen the source yet.
    pub fn connect(mut link: L, expected: &Expected, limits: Limits) -> Result<Self, Fault> {
        let mut first = frame::PREAMBLE.to_vec();
        first.extend(encode(&ToWorker::Hello {
            protocol: PROTOCOL,
            host: "ArcForge research".into(),
        })?);
        link.send(first)?;
        let mut session = Self {
            link,
            decoder: Decoder::default(),
            incoming: Vec::new(),
            limits,
            hello: expected.placeholder(),
            entries: Vec::new(),
            source_read: 0,
            last_read: None,
            output: 0,
            over: false,
        };
        let hello = match session.message()? {
            ToHost::Hello(hello) => hello,
            ToHost::Failed { error } => {
                return Err(Fault::Incompatible(error.to_string()));
            }
            other => return Err(unexpected(&other, "its hello")),
        };
        if !(PROTOCOL.min..=PROTOCOL.max).contains(&hello.protocol) {
            return Err(Fault::Incompatible(format!(
                "the worker chose protocol version {}, and this host speaks {} to {}",
                hello.protocol, PROTOCOL.min, PROTOCOL.max
            )));
        }
        // Version 1 has no optional features.
        if let Some(feature) = hello.requires.first() {
            return Err(Fault::Incompatible(format!(
                "the worker needs the feature \"{}\", which this host does not have",
                feature.escape_debug()
            )));
        }
        expected.check(&hello).map_err(Fault::Incompatible)?;
        session.hello = hello;
        Ok(session)
    }

    pub fn hello(&self) -> &Hello {
        &self.hello
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn link(&mut self) -> &mut L {
        &mut self.link
    }

    /// List the source.
    pub fn open(
        &mut self,
        source: &mut dyn Source,
        format: &str,
        extension: Option<&str>,
    ) -> Result<(), Fault> {
        self.require(format, Operation::List)?;
        self.send(&ToWorker::Open {
            format: format.into(),
            length: source.length(),
            extension: extension.map(Into::into),
        })?;
        let mut entries: Vec<Entry> = Vec::new();
        loop {
            match self.answer(source)? {
                ToHost::Entries { entries: more } => {
                    for entry in more {
                        if entry.id != entries.len() as u64 {
                            return Err(self.end(Fault::Protocol(format!(
                                "entry {} came where entry {} was due",
                                entry.id,
                                entries.len()
                            ))));
                        }
                        if entry.id >= self.limits.entries {
                            return Err(self.end(Fault::LimitExceeded("entries".into())));
                        }
                        self.check_entry(&entry)?;
                        entries.push(entry);
                    }
                }
                ToHost::Opened { entries: count, .. } => {
                    if count != entries.len() as u64 {
                        return Err(self.end(Fault::Protocol(format!(
                            "the worker says it listed {count} entries and sent {}",
                            entries.len()
                        ))));
                    }
                    break;
                }
                ToHost::Progress { .. } => {}
                other => return Err(self.end(unexpected(&other, "a listing"))),
            }
        }
        self.entries = entries;
        Ok(())
    }

    /// Read `ids`, in rising order, into `sink`. The outcomes are in the
    /// same order, one for each.
    pub fn read(
        &mut self,
        source: &mut dyn Source,
        ids: &[u64],
        sink: &mut dyn Sink,
    ) -> Result<Vec<Outcome>, Fault> {
        if self.over {
            return Err(Fault::Io("the session is over".into()));
        }
        let rising = ids.windows(2).all(|pair| pair[0] < pair[1]);
        let known = ids.last().is_none_or(|&id| id < self.entries.len() as u64);
        if !rising || !known {
            return Err(Fault::Io(
                "the host asked for entries that are not there".into(),
            ));
        }
        self.send(&ToWorker::Read {
            entries: ids.to_vec(),
        })?;
        let mut outcomes = Vec::with_capacity(ids.len());
        for &id in ids {
            let outcome = self.read_one(source, id, sink);
            outcomes.push(outcome.map_err(|fault| self.end(fault))?);
        }
        loop {
            match self.answer(source)? {
                ToHost::Done => return Ok(outcomes),
                ToHost::Progress { .. } => {}
                other => return Err(self.end(unexpected(&other, "the end of a read"))),
            }
        }
    }

    fn read_one(
        &mut self,
        source: &mut dyn Source,
        id: u64,
        sink: &mut dyn Sink,
    ) -> Result<Outcome, Fault> {
        loop {
            match self.answer(source)? {
                ToHost::EntryBegin { entry } if entry == id => break,
                ToHost::Progress { .. } => {}
                other => return Err(unexpected(&other, &format!("entry {id}"))),
            }
        }
        let entry = self.entries[id as usize].clone();
        let (mut bytes, mut crc) = (0u64, Crc32::default());
        loop {
            match self.next(source)? {
                Incoming::Data {
                    stream,
                    offset,
                    bytes: data,
                } => {
                    if stream != id || offset != bytes {
                        return Err(Fault::Protocol(format!(
                            "data for entry {stream} at {offset} came where entry {id} at {bytes} was due"
                        )));
                    }
                    bytes += data.len() as u64;
                    self.output += data.len() as u64;
                    if bytes > self.limits.entry_bytes {
                        return Err(Fault::LimitExceeded("entry bytes".into()));
                    }
                    if self.output > self.limits.output_bytes {
                        return Err(Fault::LimitExceeded("output bytes".into()));
                    }
                    if entry.bytes.is_some_and(|declared| bytes > declared) {
                        return Err(Fault::Protocol(format!(
                            "entry {id} has more data than the listing says"
                        )));
                    }
                    crc.update(&data);
                    sink.write(&entry, &data)
                        .map_err(|error| Fault::Io(error.to_string()))?;
                }
                Incoming::Message(ToHost::EntryEnd {
                    entry: ended,
                    bytes: sent,
                    error,
                }) => {
                    if ended != id || sent != bytes {
                        return Err(Fault::Protocol(format!(
                            "the worker ended entry {ended} after {sent} bytes, and entry {id} has {bytes}"
                        )));
                    }
                    return Ok(Outcome {
                        entry: id,
                        bytes,
                        crc32: crc.value(),
                        state: self.judge(&entry, bytes, crc.value(), error)?,
                    });
                }
                Incoming::Message(ToHost::Progress { .. }) => {}
                Incoming::Message(other) => {
                    return Err(unexpected(&other, &format!("the data of entry {id}")));
                }
            }
        }
    }

    /// The worker's word is not enough: size and checksum are the host's.
    fn judge(
        &self,
        entry: &Entry,
        bytes: u64,
        crc: u32,
        error: Option<Failure>,
    ) -> Result<State, Fault> {
        if let Some(error) = error {
            if error.class == Class::Cancelled {
                return Err(self.cancelled(error));
            }
            return Ok(State::Failed(error));
        }
        if let Some(declared) = entry.bytes.filter(|&declared| declared != bytes) {
            return Ok(State::Failed(Failure::new(
                Class::InvalidArchive,
                format!("the listing says {declared} bytes and {bytes} came"),
            )));
        }
        Ok(match entry.crc32 {
            Some(expected) if expected != crc => State::Failed(Failure::new(
                Class::ChecksumMismatch,
                format!("the data's CRC-32 is {crc:08x} and the listing says {expected:08x}"),
            )),
            Some(_) => State::Verified,
            None => State::Unverified,
        })
    }

    pub fn close(mut self) -> L {
        if !self.over {
            let _ = self.send(&ToWorker::Close);
        }
        self.link
    }

    fn require(&self, format: &str, operation: Operation) -> Result<(), Fault> {
        let offered = self
            .hello
            .formats
            .iter()
            .any(|offer| offer.id == format && offer.operations.contains(&operation));
        if self.over {
            return Err(Fault::Io("the session is over".into()));
        }
        if !offered {
            return Err(Fault::Incompatible(format!(
                "the provider does not offer {operation:?} for {format}"
            )));
        }
        Ok(())
    }

    fn check_entry(&mut self, entry: &Entry) -> Result<(), Fault> {
        let fault = |what: &str| Fault::Protocol(format!("entry {} has {what}", entry.id));
        let name = from_hex(&entry.name.hex).ok_or_else(|| fault("a name that is not hexadecimal"));
        let checked = name.and_then(|name| {
            if name.len() > self.limits.name_bytes {
                return Err(Fault::LimitExceeded("name bytes".into()));
            }
            let nul = match entry.name.encoding {
                NameEncoding::Utf16le => {
                    if !name.len().is_multiple_of(2) {
                        return Err(fault("half a UTF-16 unit in its name"));
                    }
                    name.as_chunks().0.contains(&[0u8, 0])
                }
                NameEncoding::Utf8 => {
                    if std::str::from_utf8(&name).is_err() {
                        return Err(fault("a UTF-8 name that is not UTF-8"));
                    }
                    name.contains(&0)
                }
                NameEncoding::Bytes => name.contains(&0),
            };
            if name.is_empty() || nul {
                return Err(fault("an empty name or a NUL in it"));
            }
            if entry.kind != Kind::File && entry.bytes.unwrap_or(0) != 0 {
                return Err(fault("data and is not a file"));
            }
            Ok(())
        });
        checked.map_err(|fault| self.end(fault))
    }

    /// The next message, after serving the reads of the source before it.
    fn answer(&mut self, source: &mut dyn Source) -> Result<ToHost, Fault> {
        match self.next(source)? {
            Incoming::Message(message) => Ok(message),
            Incoming::Data { stream, .. } => Err(self.end(Fault::Protocol(format!(
                "data for entry {stream} came where none was due"
            )))),
        }
    }

    fn next(&mut self, source: &mut dyn Source) -> Result<Incoming, Fault> {
        loop {
            match self.frame()? {
                Incoming::Message(ToHost::SourceRead {
                    read,
                    offset,
                    length,
                }) => self.serve(source, read, offset, length)?,
                Incoming::Message(ToHost::Failed { error }) => {
                    let fault = if error.class == Class::Cancelled {
                        self.cancelled(error)
                    } else {
                        Fault::Failed(error)
                    };
                    return Err(self.end(fault));
                }
                other => return Ok(other),
            }
        }
    }

    fn serve(
        &mut self,
        source: &mut dyn Source,
        read: u64,
        offset: u64,
        length: u32,
    ) -> Result<(), Fault> {
        let end = offset.checked_add(u64::from(length));
        let inside = end.is_some_and(|end| end <= source.length());
        if !inside || length == 0 || length as usize > MAX_DATA {
            return Err(self.end(Fault::Protocol(format!(
                "the worker asked for {length} bytes at {offset} of a source with {}",
                source.length()
            ))));
        }
        if self.last_read.is_some_and(|last| read <= last) {
            return Err(self.end(Fault::Protocol(format!("read {read} came twice"))));
        }
        self.last_read = Some(read);
        self.source_read += u64::from(length);
        if self.source_read > self.limits.source_bytes {
            return Err(self.end(Fault::LimitExceeded("source bytes".into())));
        }
        match source.read_at(offset, length as usize) {
            Ok(bytes) if bytes.len() == length as usize => {
                self.link.send(frame::data(read, offset, &bytes))
            }
            Ok(_) => Err(self.end(Fault::Io("the source became shorter".into()))),
            Err(error) => {
                let fault = Fault::Io(format!("the source could not be read: {error}"));
                Err(self.end(fault))
            }
        }
    }

    /// The worker may only say "cancelled" when the host asked for it.
    fn cancelled(&self, error: Failure) -> Fault {
        if self.link.cancelled() {
            Fault::Cancelled { forced: false }
        } else {
            Fault::Protocol(format!("the worker stopped without a request: {error}"))
        }
    }

    fn end(&mut self, fault: Fault) -> Fault {
        self.over = true;
        fault
    }

    fn send(&mut self, message: &ToWorker) -> Result<(), Fault> {
        self.link.send(encode(message)?)
    }

    fn message(&mut self) -> Result<ToHost, Fault> {
        match self.frame()? {
            Incoming::Message(message) => Ok(message),
            Incoming::Data { .. } => Err(self.end(Fault::Protocol(
                "data came before the worker's hello".into(),
            ))),
        }
    }

    fn frame(&mut self) -> Result<Incoming, Fault> {
        loop {
            let next = self.decoder.frame();
            match next.map_err(|error| self.end(error.into()))? {
                Some(Frame::Data {
                    stream,
                    offset,
                    bytes,
                }) => {
                    return Ok(Incoming::Data {
                        stream,
                        offset,
                        bytes,
                    });
                }
                Some(Frame::Control(json)) => {
                    let length = json.len() as u64;
                    let left = self.limits.metadata_bytes.checked_sub(length);
                    self.limits.metadata_bytes = left
                        .ok_or_else(|| self.end(Fault::LimitExceeded("metadata bytes".into())))?;
                    return serde_json::from_slice(&json)
                        .map(Incoming::Message)
                        .map_err(|error| {
                            self.end(Fault::Protocol(format!("a message is not valid: {error}")))
                        });
                }
                None => {}
            }
            self.incoming.clear();
            match self.link.receive(&mut self.incoming) {
                Ok(true) => self.decoder.push(&self.incoming),
                Ok(false) => {
                    self.over = true;
                    let ended = self.link.ended();
                    // A process that ended by itself inside a frame is an
                    // ended process. One that says it is fine is not.
                    return Err(match (&ended, self.decoder.finish()) {
                        (
                            Fault::Ended {
                                status: Some(0), ..
                            },
                            Err(error),
                        ) => error.into(),
                        (Fault::Ended { status: None, .. }, Err(error)) => error.into(),
                        _ => ended,
                    });
                }
                Err(fault) => return Err(self.end(fault)),
            }
        }
    }
}

enum Incoming {
    Message(ToHost),
    Data {
        stream: u64,
        offset: u64,
        bytes: Vec<u8>,
    },
}

fn unexpected(message: &ToHost, due: &str) -> Fault {
    let name = match message {
        ToHost::Hello(_) => "hello",
        ToHost::SourceRead { .. } => "source_read",
        ToHost::Entries { .. } => "entries",
        ToHost::Opened { .. } => "opened",
        ToHost::Progress { .. } => "progress",
        ToHost::EntryBegin { .. } => "entry_begin",
        ToHost::EntryEnd { .. } => "entry_end",
        ToHost::Done => "done",
        ToHost::Failed { .. } => "failed",
    };
    Fault::Protocol(format!("\"{name}\" came where {due} was due"))
}

fn encode(message: &ToWorker) -> Result<Vec<u8>, Fault> {
    let json = serde_json::to_vec(message).map_err(|error| Fault::Io(error.to_string()))?;
    Ok(frame::control(&json))
}
