//! The layout of a DSF file, from Sony's "DSF File Format Specification",
//! version 1.01.
//!
//! A file is a `DSD ` header, a `fmt ` part, a `data` part with the audio,
//! and an ID3v2 tag at the end. Every number is stored lowest byte first.

use crate::Error;

/// The `DSD ` header: its name, its size, the file's size and the place of
/// the tag.
pub const HEADER: usize = 28;
/// The `fmt ` part as every file has it. The specification says "usually".
pub const USUAL_FORMAT: usize = 52;
/// The name and size a `data` part begins with.
pub const DATA_HEADER: usize = 12;
/// What is read of a file's start when it is opened: everything before the
/// audio, when the `fmt ` part is of the usual size.
pub const START: usize = HEADER + USUAL_FORMAT + DATA_HEADER;

/// The bytes of one channel that are stored together, before the same
/// number of the next channel.
pub const BLOCK: usize = 4096;

/// The rate of the first DSD, which the others are multiples of.
pub const DSD64: u32 = 64 * 44_100;

/// What the header and the `fmt ` part say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// Where the tag begins, when there is one.
    pub tag_at: Option<u64>,
    /// The size of the `fmt ` part, with its name and size.
    pub format_size: u64,
    /// The layout of the channels, as the format numbers them: see
    /// [`FOUR_WITH_LOW`].
    pub channel_type: u32,
    pub channels: u32,
    /// Bits a second in each channel.
    pub rate: u32,
    /// Whether the first bit in time is the lowest of each byte. Otherwise
    /// it is the highest.
    pub lowest_bit_first: bool,
    /// Bits in each channel.
    pub samples: u64,
}

/// The channel type of the one layout whose channels are not in the order
/// the player takes them in: left, right, centre and low frequency.
pub const FOUR_WITH_LOW: u32 = 5;

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
}

/// Whether a file that starts with these bytes is a DSF file: it begins
/// with the header's name and size.
pub fn begins(start: &[u8]) -> bool {
    start.len() >= 12 && &start[..4] == b"DSD " && u64_at(start, 4) == HEADER as u64
}

/// Reads the header and the `fmt ` part from the start of a file.
pub fn format(start: &[u8]) -> Result<Format, Error> {
    if !begins(start) {
        return Err(Error::Invalid(
            "the file does not begin with the header of a DSF file".into(),
        ));
    }
    if start.len() < HEADER + USUAL_FORMAT {
        return Err(Error::Invalid(format!(
            "the file ends after {} bytes, inside its headers",
            start.len()
        )));
    }
    let tag_at = u64_at(start, 20);
    let part = &start[HEADER..];
    if &part[..4] != b"fmt " {
        return Err(Error::Invalid(
            "the part after the header is not the fmt part".into(),
        ));
    }
    let format_size = u64_at(part, 4);
    if format_size < USUAL_FORMAT as u64 {
        return Err(Error::Invalid(format!(
            "the fmt part says it is {format_size} bytes, and it holds {USUAL_FORMAT} at least"
        )));
    }
    let version = u32_at(part, 12);
    if version != 1 {
        return Err(Error::Unsupported(format!(
            "version {version} of the DSF format; this decoder reads version 1"
        )));
    }
    let id = u32_at(part, 16);
    if id != 0 {
        return Err(Error::Unsupported(format!(
            "audio in format {id}; this decoder reads plain DSD, which is format 0"
        )));
    }
    let channels = u32_at(part, 24);
    if !(1..=6).contains(&channels) {
        return Err(Error::Unsupported(format!(
            "{channels} channels; a DSF file has from 1 to 6"
        )));
    }
    let rate = u32_at(part, 28);
    if ![1, 2, 4, 8].contains(&(rate / DSD64)) || !rate.is_multiple_of(DSD64) {
        return Err(Error::Unsupported(format!(
            "DSD at {rate} bits a second; this decoder plays 64, 128, 256 and 512 times 44100"
        )));
    }
    let lowest_bit_first = match u32_at(part, 32) {
        1 => true,
        8 => false,
        other => {
            return Err(Error::Invalid(format!(
                "{other} bits per sample, which says the order of the bits and is 1 or 8"
            )));
        }
    };
    let block = u32_at(part, 44);
    if block as usize != BLOCK {
        return Err(Error::Unsupported(format!(
            "blocks of {block} bytes; a DSF file has blocks of {BLOCK}"
        )));
    }
    Ok(Format {
        tag_at: (tag_at != 0).then_some(tag_at),
        format_size,
        channel_type: u32_at(part, 20),
        channels,
        rate,
        lowest_bit_first,
        samples: u64_at(part, 36),
    })
}

/// Reads the name and size a `data` part begins with, and gives how many
/// bytes of audio it says it holds.
pub fn data(header: &[u8]) -> Result<u64, Error> {
    if header.len() < DATA_HEADER || &header[..4] != b"data" {
        return Err(Error::Invalid(
            "the part after the fmt part is not the data part".into(),
        ));
    }
    let size = u64_at(header, 4);
    size.checked_sub(DATA_HEADER as u64).ok_or_else(|| {
        Error::Invalid(format!(
            "the data part says it is {size} bytes, fewer than its own first {DATA_HEADER}"
        ))
    })
}
