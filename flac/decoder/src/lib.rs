//! A FLAC decoder, written from RFC 9639.
//!
//! [`Reader`] opens a native FLAC stream from anything that can be read and
//! repositioned: it reads the metadata blocks (stream information, seek
//! table, comments and pictures) and stops at the first frame. Audio is then
//! decoded a frame at a time with [`Reader::next_block`].
//!
//! The crate has no dependencies and uses no `unsafe`. It is the codec of the
//! Softaux FLAC decoder plugin, kept apart from the plugin so that it builds
//! and is tested natively.

mod bits;
mod crc;
mod frame;
mod metadata;
mod reader;

pub use frame::{Block, ChannelAssignment, FrameError, FrameHeader, parse_frame_header};
pub use metadata::{Metadata, SeekPoint, StreamInfo, is_flac, read_metadata};
pub use reader::{Damage, Reader};
pub use softaux_vorbis_comment::{Picture, Tag, standard_key};

/// Why a stream could not be opened or decoded.
#[derive(Debug)]
pub enum Error {
    /// Reading from the source failed.
    Io(std::io::Error),
    /// The source does not start with a FLAC stream.
    NotFlac,
    /// The stream breaks the format's rules or is cut short. The text names
    /// what was wrong.
    Invalid(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(error) => write!(formatter, "reading failed: {error}"),
            Error::NotFlac => formatter.write_str("not a FLAC stream"),
            Error::Invalid(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Io(error)
    }
}
