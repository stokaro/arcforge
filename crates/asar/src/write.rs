//! Writes a new archive and reads it back.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::ControlFlow;

use sha2::{Digest as _, Sha256};

use crate::CHUNK;
use crate::archive::{Archive, Data, sums};
use crate::entry::{Entry, Kind};
use crate::error::{Error, Result};
use crate::header::head;
use crate::plan::{Kept, Plan};
use crate::progress::{Count, Phase, Progress, unwatched};
use crate::read::{Checking, read_known};

/// What the asar program uses, and what Electron reads at once.
pub(crate) const BLOCK: u64 = 4 * 1024 * 1024;

/// The SHA-256 of a file and of its blocks.
struct Sums {
    file: Sha256,
    block: Sha256,
    left: u64,
    blocks: Vec<[u8; 32]>,
}

impl Sums {
    fn new() -> Self {
        Self {
            file: Sha256::new(),
            block: Sha256::new(),
            left: BLOCK,
            blocks: Vec::new(),
        }
    }

    fn update(&mut self, mut bytes: &[u8]) {
        self.file.update(bytes);
        while !bytes.is_empty() {
            let count = usize::try_from(self.left)
                .unwrap_or(usize::MAX)
                .min(bytes.len());
            self.block.update(&bytes[..count]);
            self.left -= count as u64;
            bytes = &bytes[count..];
            if self.left == 0 {
                self.end_block();
            }
        }
    }

    fn end_block(&mut self) {
        self.blocks
            .push(std::mem::take(&mut self.block).finalize().into());
        self.left = BLOCK;
    }

    /// The field of the list. An empty file has the checksum of one block.
    fn finish(mut self) -> String {
        if self.left < BLOCK || self.blocks.is_empty() {
            self.end_block();
        }
        integrity(&self.file.finalize().into(), &self.blocks)
    }
}

/// The `integrity` field as the asar program writes it.
pub(crate) fn integrity(file: &[u8; 32], blocks: &[[u8; 32]]) -> String {
    let hex = |json: &mut String, sum: &[u8; 32]| {
        json.push('"');
        for byte in sum {
            // Writing to a string does not fail.
            let _ = write!(json, "{byte:02x}");
        }
        json.push('"');
    };
    let mut json = String::from(r#"{"algorithm":"SHA256","hash":"#);
    hex(&mut json, file);
    let _ = write!(json, r#","blockSize":{BLOCK},"blocks":["#);
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        hex(&mut json, block);
    }
    json.push_str("]}");
    json
}

/// Where a new file goes: into the output, with all that is counted on the
/// way.
struct Target<'a, 'b, 'c, W> {
    output: &'a mut W,
    data: &'a mut Sha256,
    count: &'a mut Count<'b, 'c>,
    sums: Sums,
    size: u64,
    written: u64,
    /// Why it stopped. The caller's function can turn an error into another.
    failure: Option<Error>,
}

impl<W: Write> Target<'_, '_, '_, W> {
    fn take(&mut self, bytes: &[u8]) -> Result<()> {
        let written = self.written + bytes.len() as u64;
        if written > self.size {
            return Err(Error::ContentsSize {
                expected: self.size,
                written,
            });
        }
        self.output.write_all(bytes)?;
        self.data.update(bytes);
        self.sums.update(bytes);
        self.written = written;
        self.count.bytes(bytes.len());
        self.count.report()
    }
}

impl<W: Write> Write for Target<'_, '_, '_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.failure.is_none() {
            match self.take(bytes) {
                Ok(()) => return Ok(bytes.len()),
                Err(failure) => self.failure = Some(failure),
            }
        }
        Err(io::Error::other("the archive cannot be written"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A new archive that was written, and what it must read back as.
/// [`Plan::write`] gives one.
#[derive(Debug)]
pub struct Written<'a, R> {
    archive: &'a Archive,
    source: R,
    kept: Kept,
    /// The items of the new list in its order.
    order: Vec<usize>,
    /// The size of each new file and whether it is executable, by its item.
    new: HashMap<usize, (u64, bool)>,
    list_sha256: [u8; 32],
    data_sha256: [u8; 32],
    length: u64,
}

/// What reading a new archive back has found.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub struct Verified {
    /// How many files that were in the archive before have no checksum. Their
    /// data is the same as in the old archive.
    pub unchecked: usize,
    /// The files that do not match their checksum and did not before the
    /// change either, as indexes of the new archive. They were copied as they
    /// are.
    pub damaged: Vec<usize>,
}

impl<'a, T, R: Read + Seek> Plan<'a, T, R> {
    /// Write the new archive at the place where `output` is.
    ///
    /// `contents` writes the data of one new file, all of its bytes in any
    /// number of parts. It is called once for each, in the order in which the
    /// data is stored. `output` needs [`Seek`] because the checksums of the
    /// new files are in the list, which comes first and is written again at
    /// the end.
    ///
    /// Do not write over the file that the archive is read from. Write a new
    /// one, look at it with [`Written::verify`], and put it in the place of
    /// the old one then.
    pub fn write<W: Write + Seek>(
        self,
        output: W,
        contents: impl FnMut(&T, &mut dyn Write) -> io::Result<()>,
    ) -> Result<Written<'a, R>> {
        self.write_with_progress(output, contents, unwatched)
    }

    /// The same with a callback that can stop it. `progress` is called after
    /// each part of the data.
    pub fn write_with_progress<W: Write + Seek>(
        mut self,
        mut output: W,
        mut contents: impl FnMut(&T, &mut dyn Write) -> io::Result<()>,
        mut progress: impl FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Written<'a, R>> {
        let files = (self.ends.len() + self.new.len()) as u64;
        let mut count = Count::new(&mut progress, Phase::Writing, files);
        count.report()?;
        let start = output.stream_position()?;
        output.write_all(&head(&self.tree.write())?)?;
        let mut data = Sha256::new();
        let mut chunk = vec![0; CHUNK];
        let mut ends = self.ends.iter().peekable();
        for &((from, to), at) in &self.kept.parts {
            self.source
                .seek(SeekFrom::Start(self.archive.data_start() + from))?;
            let mut position = from;
            while position < to {
                let part = &mut chunk[..(to - position).min(CHUNK as u64) as usize];
                read_known(&mut self.source, part)?;
                output.write_all(part)?;
                data.update(&*part);
                position += part.len() as u64;
                while ends.next_if(|&&end| end <= at + position - from).is_some() {
                    count.one_more();
                }
                count.bytes(part.len());
                count.report()?;
            }
        }
        count.done(self.ends.len() as u64);
        for file in &self.new {
            let mut target = Target {
                output: &mut output,
                data: &mut data,
                count: &mut count,
                sums: Sums::new(),
                size: file.size,
                written: 0,
                failure: None,
            };
            let result = contents(&file.contents, &mut target);
            let Target {
                sums,
                written,
                failure,
                ..
            } = target;
            if let Some(failure) = failure {
                return Err(failure);
            }
            result?;
            if written != file.size {
                return Err(Error::ContentsSize {
                    expected: file.size,
                    written,
                });
            }
            self.tree.set(file.item, "integrity", &sums.finish());
            count.one_more();
            count.report()?;
        }
        let json = self.tree.write();
        let head = head(&json)?;
        if head.len() as u64 != self.head {
            return Err(Error::Verification("the length of the list"));
        }
        output.seek(SeekFrom::Start(start))?;
        output.write_all(&head)?;
        let length = self.len();
        output.seek(SeekFrom::Start(start + length))?;
        output.flush()?;
        Ok(Written {
            archive: self.archive,
            order: self.tree.walk(),
            new: self
                .new
                .iter()
                .map(|file| (file.item, (file.size, file.executable)))
                .collect(),
            source: self.source,
            kept: self.kept,
            list_sha256: Sha256::digest(&json).into(),
            data_sha256: data.finalize().into(),
            length,
        })
    }
}

impl<R: Read + Seek> Written<'_, R> {
    /// The length of the new archive.
    #[expect(clippy::len_without_is_empty, reason = "an archive is never empty")]
    pub fn len(&self) -> u64 {
        self.length
    }

    /// The checksum that Electron compares with the one stored in the app.
    /// See [the overview](crate#electrons-checksum-of-the-list).
    pub fn header_sha256(&self) -> [u8; 32] {
        self.list_sha256
    }

    /// Compare the new archive with what was planned and written: its list,
    /// each entry in it, and all of its data. `archive` is the new archive,
    /// opened from `source`.
    pub fn verify<N: Read + Seek>(self, archive: &Archive, source: N) -> Result<Verified> {
        self.verify_with_progress(archive, source, unwatched)
    }

    /// The same with a callback that can stop it. `progress` is called after
    /// each part of the data.
    pub fn verify_with_progress<N: Read + Seek>(
        mut self,
        archive: &Archive,
        mut source: N,
        mut progress: impl FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Verified> {
        let mut files = self.check_list(archive)?;
        files.sort_unstable();
        let mut count = Count::new(&mut progress, Phase::Checking, files.len() as u64);
        count.report()?;

        // Read all of the data once, and each file in it on the way.
        let mut verified = Verified::default();
        let start = archive.data_start();
        source.seek(SeekFrom::Start(start))?;
        let mut data = Reading {
            source: &mut source,
            position: start,
            hash: Sha256::new(),
            chunk: vec![0; CHUNK],
        };
        let mut end = start;
        for group in files.chunk_by(|left, right| left.1 == right.1 && left.0 == right.0) {
            let (from, to, _) = group[0];
            // A file that shares a part of its data with one before it is
            // read again on its own.
            let apart = from >= end || from == to;
            data.read_to(from, &mut count, &mut |_| {})?;
            let mut checks: Vec<_> = group
                .iter()
                .map(|&(.., index)| {
                    file_sums(&archive.entries[index])
                        .filter(|_| apart)
                        .and_then(|sums| Checking::new(sums, to - from).ok())
                })
                .collect();
            data.read_to(to, &mut count, &mut |bytes| {
                for check in &mut checks {
                    if check
                        .as_mut()
                        .is_some_and(|check| check.update(bytes).is_err())
                    {
                        *check = None;
                    }
                }
            })?;
            end = end.max(to);
            for (check, &(.., index)) in checks.into_iter().zip(group) {
                count.one_more();
                if check.is_some_and(|check| check.finish().is_ok()) {
                    continue;
                }
                if !apart && file_sums(&archive.entries[index]).is_some() {
                    let good = matches(archive, index, &mut *data.source, &mut count)?;
                    data.source.seek(SeekFrom::Start(data.position))?;
                    if good {
                        continue;
                    }
                }
                let item = self.order[index];
                if self.new.contains_key(&item) {
                    return Err(Error::Verification("the data of a new file"));
                }
                let old = item - 1;
                if file_sums(&self.archive.entries[old]).is_none() {
                    verified.unchecked += 1;
                } else if matches(self.archive, old, &mut self.source, &mut count)? {
                    return Err(Error::Verification("the data of a file"));
                } else {
                    verified.damaged.push(index);
                }
            }
        }
        data.read_to(self.length, &mut count, &mut |_| {})?;
        if data.hash.finalize()[..] != self.data_sha256[..] {
            return Err(Error::Verification("the data"));
        }
        Ok(verified)
    }

    /// Compare the list, and what each kept entry has in it. Returns where
    /// each file in the archive starts and ends, with its index.
    fn check_list(&self, archive: &Archive) -> Result<Vec<(u64, u64, usize)>> {
        if archive.header_sha256() != self.list_sha256 || archive.length() != self.length {
            return Err(Error::Verification("the list or the length"));
        }
        if archive.entries.len() != self.order.len() {
            return Err(Error::Verification("the number of entries"));
        }
        let mut files = Vec::new();
        for (index, (&item, entry)) in self.order.iter().zip(&archive.entries).enumerate() {
            let right = match (self.new.get(&item), self.archive.entries.get(item - 1)) {
                (Some(&(size, executable)), _) => matches!(
                    &entry.kind,
                    Kind::File(file) if file.size == size
                        && file.offset.is_some()
                        && file.executable == executable
                ),
                (None, Some(old)) => {
                    let mut kind = old.kind.clone();
                    if let Kind::File(file) = &mut kind {
                        file.offset = file.offset.map(|offset| self.kept.place(offset));
                    }
                    entry.kind == kind
                        && entry.unpacked == old.unpacked
                        && entry.problem == old.problem
                }
                (None, None) => entry.kind == Kind::Folder,
            };
            let data = archive.data(index);
            if !right || matches!(data, Some(Data::Cut | Data::Invalid(_))) {
                return Err(Error::Verification("an entry of the list"));
            }
            if let Some(Data::Inside(place)) = data {
                files.push((place.start, place.end, index));
            }
        }
        Ok(files)
    }
}

/// The checksums of a file, when it has some that can be compared.
fn file_sums(entry: &Entry) -> Option<&crate::entry::Sha256Sums> {
    match &entry.kind {
        Kind::File(file) => sums(file).ok().flatten(),
        _ => None,
    }
}

/// Whether a file has the SHA-256 that the list says.
fn matches(
    archive: &Archive,
    index: usize,
    source: &mut (impl Read + Seek),
    count: &mut Count<'_, '_>,
) -> Result<bool> {
    let read = |count: &mut Count<'_, '_>| -> Result<()> {
        let mut file = archive.read(index, source)?;
        let mut chunk = vec![0; CHUNK];
        while file.read(&mut chunk)? > 0 {
            count.report()?;
        }
        Ok(())
    };
    match read(count) {
        Ok(()) => Ok(true),
        Err(Error::Invalid(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Reads the data of the new archive from its start to its end.
struct Reading<'a, N> {
    source: &'a mut N,
    position: u64,
    hash: Sha256,
    chunk: Vec<u8>,
}

impl<N: Read + Seek> Reading<'_, N> {
    fn read_to(
        &mut self,
        to: u64,
        count: &mut Count<'_, '_>,
        each: &mut dyn FnMut(&[u8]),
    ) -> Result<()> {
        while self.position < to {
            let part = &mut self.chunk[..(to - self.position).min(CHUNK as u64) as usize];
            read_known(&mut *self.source, part)?;
            self.hash.update(&*part);
            each(part);
            self.position += part.len() as u64;
            count.bytes(part.len());
            count.report()?;
        }
        Ok(())
    }
}
