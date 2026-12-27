//! What a build that reads only ZIP and `.tar.gz` has in place of the other
//! stream encoders.

use std::convert::Infallible;
use std::io::{self, Read, Write};
use std::marker::PhantomData;

use super::super::super::{ArchiveError, CreateCompression};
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

/// No value of this type exists: this build writes no ZIP.
pub(in crate::archive) struct ZipEncoder<W>(Infallible, PhantomData<W>);

pub(in crate::archive) fn zip_encoder_memory(
    _compression: CreateCompression,
    _size: Option<u64>,
) -> Option<u64> {
    None
}

impl<W: Write> ZipEncoder<W> {
    pub(in crate::archive) fn new(
        _compression: CreateCompression,
        _size: Option<u64>,
        _inner: W,
    ) -> Result<Self, ArchiveError> {
        Err(super::super::super::capabilities::not_in_this_build(
            "this ZIP method",
        ))
    }

    pub(in crate::archive) fn finish(self) -> io::Result<W> {
        match self.0 {}
    }
}

impl<W: Write> Write for ZipEncoder<W> {
    fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
        match self.0 {}
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.0 {}
    }
}
