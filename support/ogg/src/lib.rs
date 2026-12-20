//! The Ogg container (RFC 3533): a file as pages, and one stream of it as
//! packets. Nothing here knows what the packets hold.
//!
//! [`Pages`] finds the pages of a file, leaving out what is not a page and
//! pages whose checksum is wrong. [`Packets`] puts the packets of one
//! stream together from them, and says where pages were missing.

mod crc;
mod packets;
mod pages;

use std::fmt;
use std::io;

pub use packets::{Event, Gap, MOST_PACKET_BYTES, Packet, Packets, TooLarge};
pub use pages::{MOST_BAD_PAGES, Page, Pages};

/// Why reading stopped.
#[derive(Debug)]
pub enum Error {
    /// The source could not be read.
    Io(io::Error),
    /// So much of the file looks like pages and is not that the rest of it
    /// is given up: [`MOST_BAD_PAGES`] of them had a wrong checksum.
    TooDamaged {
        /// Where in the file the last of them begins.
        offset: u64,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "the file could not be read: {error}"),
            Self::TooDamaged { offset } => write!(
                formatter,
                "too many damaged Ogg pages, the last at byte {offset}"
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::TooDamaged { .. } => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
