//! Opus audio for the Softaux Opus decoder plugin.
//!
//! The decoding of a packet is the `opuscule` crate's, and the reading of
//! the Ogg container the `softaux-ogg` crate's. What is here is what the
//! player needs around them: whether a file is Opus ([`probe`]), and the
//! file ([`OpusFile`]) with its format, its exact length, its tags and
//! pictures, and its audio without what the encoder added at either end.
//!
//! Design: "Opus Decoder Design" in Nornheim Architect.

mod file;
mod head;
mod packets;
mod tags;

use std::io;

pub use file::{OpusFile, probe};
pub use packets::{Layout, MOST_FRAMES, PacketDecoder, PacketError, SAMPLE_RATE, packet_frames};
pub use softaux_vorbis_comment::{Picture, Tag};

/// Why a file could not be opened or decoded.
#[derive(Debug)]
pub enum Error {
    /// Reading from the source failed.
    Io(io::Error),
    /// The file is not Opus, or is Opus of a kind this crate does not
    /// play. The text names which.
    Unsupported(String),
    /// The file breaks the format's rules. The text names what was wrong.
    Invalid(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(error) => write!(formatter, "reading failed: {error}"),
            Error::Unsupported(reason) | Error::Invalid(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}

impl From<softaux_ogg::Error> for Error {
    fn from(error: softaux_ogg::Error) -> Self {
        match error {
            softaux_ogg::Error::Io(error) => Error::Io(error),
            damaged @ softaux_ogg::Error::TooDamaged { .. } => Error::Invalid(damaged.to_string()),
        }
    }
}

/// What is known of a file's audio without decoding it. The sample rate
/// is always [`SAMPLE_RATE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub channels: u32,
    /// The length in frames, to the frame: that of the audio before it was
    /// encoded.
    pub frames: u64,
    /// Bits a second, over the whole file. Nought for a file of no audio.
    pub bit_rate: u32,
}
