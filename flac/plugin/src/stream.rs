//! The host's input stream as something the decoder library can read from
//! and reposition.

use std::io::{self, Read, Seek, SeekFrom};

use crate::bindings::softaux::plugin::io::{InputStream, IoError};

fn io_error(error: IoError) -> io::Error {
    match error {
        IoError::OutOfRange => {
            io::Error::new(io::ErrorKind::InvalidInput, "beyond the end of the file")
        }
        IoError::Failed(reason) => io::Error::other(reason),
    }
}

/// Reads as much as the host gives in one call, up to the buffer's size.
/// Each call copies into the plugin's memory, so the library asks for its
/// audio in large pieces.
fn read(input: &InputStream, buffer: &mut [u8]) -> io::Result<usize> {
    let wanted = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
    let bytes = input.read(wanted).map_err(io_error)?;
    // The host gives no more than was asked for; were it to, the rest is
    // not taken.
    let count = bytes.len().min(buffer.len());
    buffer[..count].copy_from_slice(&bytes[..count]);
    Ok(count)
}

fn seek(input: &InputStream, to: SeekFrom) -> io::Result<u64> {
    let size = input.size();
    let position = match to {
        SeekFrom::Start(position) => Some(position),
        SeekFrom::End(offset) => size.checked_add_signed(offset),
        SeekFrom::Current(offset) => input.position().checked_add_signed(offset),
    };
    // A place past the end is the end: there is nothing to read at either.
    let position = position
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "before the start of the file"))?
        .min(size);
    input.seek(position).map_err(io_error)?;
    Ok(position)
}

/// A stream the host lends for one call.
pub struct Borrowed<'a>(&'a InputStream);

impl<'a> Borrowed<'a> {
    pub fn new(input: &'a InputStream) -> Self {
        Self(input)
    }
}

impl Read for Borrowed<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        read(self.0, buffer)
    }
}

impl Seek for Borrowed<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        seek(self.0, to)
    }
}

/// A stream the host has handed over for the life of the instance.
pub struct Owned(InputStream);

impl Owned {
    pub fn new(input: InputStream) -> Self {
        Self(input)
    }
}

impl Read for Owned {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        read(&self.0, buffer)
    }
}

impl Seek for Owned {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        seek(&self.0, to)
    }
}
