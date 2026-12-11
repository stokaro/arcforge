//! What a build that reads only ZIP and `.tar.gz` has in place of the other
//! stream encoders.

use std::convert::Infallible;
use std::io::{self, Read, Write};
use std::marker::PhantomData;

use super::super::super::ArchiveError;
use super::super::StreamFormat;
use super::KeptHeader;

/// No value of this type exists, as no format has an encoder here.
pub(in crate::archive) struct Encoder<W>(Infallible, PhantomData<W>);

impl<W: Write> Encoder<W> {
    pub(super) fn new(
        format: StreamFormat,
        _level: u32,
        _inner: W,
        _kept: Option<&KeptHeader>,
    ) -> Result<Self, ArchiveError> {
        Err(super::super::super::capabilities::not_in_this_build(
            format.name(),
        ))
    }

    pub(super) fn writer(&mut self) -> &mut dyn Write {
        match self.0 {}
    }

    pub(super) fn finish(self) -> io::Result<W> {
        match self.0 {}
    }
}

/// Never called: [`super::check_write_options`] refuses the format first.
pub(super) fn zstd(_source: &mut impl Read, _target: &mut impl Write) {}
