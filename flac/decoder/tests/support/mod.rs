//! What the tests share.
#![allow(
    dead_code,
    reason = "each test file uses its own part of the support code"
)]

pub mod files;
pub mod writer;

use std::io::Cursor;

use softaux_flac::{Error, Reader};
use writer::{Frame, StreamInfoFields};

/// Decodes a whole stream held in memory: the samples of each channel.
pub fn decode(stream: Vec<u8>) -> Result<Vec<Vec<i64>>, Error> {
    let mut reader = Reader::open(Cursor::new(stream))?;
    let mut channels = vec![Vec::new(); reader.metadata().stream_info.channels as usize];
    while let Some(block) = reader.next_block()? {
        for (index, channel) in channels.iter_mut().enumerate() {
            channel.extend_from_slice(block.channel(index));
        }
    }
    Ok(channels)
}

/// A stream holding these frames and nothing but the stream information,
/// which is taken from the first frame.
pub fn stream_of(frames: &[Frame]) -> Vec<u8> {
    let first = &frames[0];
    let mut info = StreamInfoFields::new(first.channels.len() as u32, first.bits_per_sample);
    info.min_block_size = first.block_size() as u16;
    info.max_block_size = first.block_size() as u16;
    writer::stream(&info, &[], frames)
}

/// The samples one frame decodes to.
pub fn decode_frame(frame: &Frame) -> Vec<Vec<i64>> {
    decode(stream_of(std::slice::from_ref(frame))).expect("the frame decodes")
}

/// What decoding a stream fails with, as text.
pub fn decode_error(stream: Vec<u8>) -> String {
    match decode(stream) {
        Ok(_) => panic!("the stream decoded"),
        Err(error) => error.to_string(),
    }
}

/// A source that counts the bytes read from it.
pub struct Counted {
    pub inner: Cursor<Vec<u8>>,
    pub bytes_read: u64,
}

impl Counted {
    pub fn new(stream: Vec<u8>) -> Self {
        Self {
            inner: Cursor::new(stream),
            bytes_read: 0,
        }
    }
}

impl std::io::Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.bytes_read += count as u64;
        Ok(count)
    }
}

impl std::io::Seek for Counted {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}
