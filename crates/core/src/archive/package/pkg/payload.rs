//! Look at the decoded magic once. Starting a second decoder here would
//! spend the input budget twice on the first compressed chunk.

use super::super::super::tar::input::TarInput;
use super::ArchiveError;

pub(super) struct Payload<'a> {
    magic: [u8; 4],
    replay: usize,
    input: &'a mut dyn TarInput,
}

impl<'a> Payload<'a> {
    pub(super) fn start(input: &'a mut dyn TarInput) -> Result<Self, ArchiveError> {
        let mut magic = [0; 4];
        if input.read_full(&mut magic)? != magic.len() {
            return Err(ArchiveError::InvalidArchive(
                "Incomplete package payload header".into(),
            ));
        }
        Ok(Self {
            magic,
            replay: 0,
            input,
        })
    }

    pub(super) fn is_apple(&self) -> bool {
        super::apple::raw(&self.magic)
    }
    fn left(&self) -> u64 {
        (self.magic.len() - self.replay) as u64
    }
}

impl TarInput for Payload<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        if self.replay == self.magic.len() {
            return self.input.read(buffer);
        }
        let n = buffer.len().min(self.left() as usize);
        buffer[..n].copy_from_slice(&self.magic[self.replay..self.replay + n]);
        self.replay += n;
        Ok(n)
    }
    fn skip(&mut self, count: u64) -> Result<u64, ArchiveError> {
        let from_magic = count.min(self.left());
        self.replay += from_magic as usize;
        if count == from_magic {
            return Ok(count);
        }
        Ok(from_magic + self.input.skip(count - from_magic)?)
    }
    fn position(&self) -> u64 {
        self.input.position() - self.left()
    }
    fn source_position(&self) -> u64 {
        self.input.source_position()
    }
    fn check(&self) -> Result<(), ArchiveError> {
        self.input.check()
    }
    fn skip_step(&self) -> u64 {
        self.input.skip_step()
    }
}
