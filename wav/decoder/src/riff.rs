//! The WAV file around its audio: how it begins, and its format chunk.
//!
//! A WAV file is a `RIFF` chunk of the kind `WAVE` that holds further
//! chunks, each a name of four letters, a length of 32 bits and that many
//! bytes, with one more where the length is odd. Numbers have their lowest
//! byte first.

use crate::Error;

/// The bytes a file begins with before its first chunk: `RIFF`, a length
/// and `WAVE`.
pub const START: usize = 12;

/// The bytes of a chunk before what it holds: its name and its length.
pub const CHUNK_HEADER: usize = 8;

/// The bytes of a format chunk that every file has, and of one with the
/// extensible header.
pub const FORMAT: usize = 16;
pub const EXTENSIBLE_FORMAT: usize = 40;

/// The format numbers this crate plays, and the one that says the format
/// is named further in.
const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;

/// What follows the format number in the sixteen bytes the extensible
/// header names a format with, for the formats that have a number.
const SUB_FORMAT_REST: [u8; 14] = [
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

/// The most channels played: as many as the player has places for.
pub const MOST_CHANNELS: u32 = 8;

/// Whether a file begins as a WAV file does.
pub fn begins(start: &[u8]) -> bool {
    start.len() >= START && &start[..4] == b"RIFF" && &start[8..12] == b"WAVE"
}

/// How a sample is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// One byte, from 0 to 255 with silence at 128.
    Unsigned,
    /// Two to four bytes, a whole number with a sign.
    Signed,
    /// Four or eight bytes, a float with full scale at 1.
    Float,
}

/// What a format chunk says of the audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub encoding: Encoding,
    pub channels: u32,
    pub sample_rate: u32,
    /// The bytes one sample is stored in.
    pub sample_bytes: usize,
    /// How many of a sample's bits are in use: fewer than it is stored in
    /// for audio of, say, 20 bits in three bytes.
    pub bits: u32,
}

impl Format {
    /// The bytes of one frame.
    pub fn frame_bytes(&self) -> usize {
        self.sample_bytes * self.channels as usize
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// A chunk's name and the length of what it holds, from the eight bytes it
/// begins with.
pub fn chunk(header: &[u8]) -> ([u8; 4], u64) {
    let name = [header[0], header[1], header[2], header[3]];
    (name, u64::from(u32_at(header, 4)))
}

/// What a format that is not played is called.
fn name(format: u16) -> String {
    let name = match format {
        0x0002 => "Microsoft ADPCM",
        0x0006 => "A-law",
        0x0007 => "µ-law",
        0x0011 => "IMA ADPCM",
        0x0031 => "GSM",
        0x0050 => "MPEG audio",
        0x0055 => "MP3",
        0x0092 => "Dolby AC-3",
        0x00FF | 0x1610 => "AAC",
        0x0161..=0x0163 => "Windows Media Audio",
        0x2000 => "Dolby AC-3",
        0x2001 => "DTS",
        0x674F..=0x6751 | 0x676F..=0x6771 => "Vorbis",
        0xF1AC => "FLAC",
        _ => return format!("audio in format {format:#06x}"),
    };
    name.to_owned()
}

/// Reads a format chunk: what it holds, or as much of that as the chunk
/// was long.
pub fn format(body: &[u8]) -> Result<Format, Error> {
    if body.len() < FORMAT {
        return Err(Error::Invalid(format!(
            "the format chunk is {} bytes, and the format takes {FORMAT}",
            body.len()
        )));
    }
    let stated = u16_at(body, 0);
    let channels = u32::from(u16_at(body, 2));
    let sample_rate = u32_at(body, 4);
    let frame_bytes = usize::from(u16_at(body, 12));
    let stored_bits = u32::from(u16_at(body, 14));

    let (number, valid_bits) = if stated == EXTENSIBLE {
        if body.len() < EXTENSIBLE_FORMAT {
            return Err(Error::Invalid(format!(
                "the format chunk is {} bytes, and the extensible format takes {EXTENSIBLE_FORMAT}",
                body.len()
            )));
        }
        let sub_format = &body[24..40];
        if sub_format[2..] != SUB_FORMAT_REST {
            let named: String = sub_format
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            return Err(Error::Unsupported(format!(
                "the file holds audio in a format named {named}, and only uncompressed audio is played"
            )));
        }
        (u16_at(sub_format, 0), u32::from(u16_at(body, 18)))
    } else {
        (stated, 0)
    };
    // Before anything else is looked at: a compressed format has numbers
    // in the other fields that mean nothing here.
    if number != PCM && number != FLOAT {
        return Err(Error::Unsupported(format!(
            "the file holds {}, and only uncompressed audio is played",
            name(number)
        )));
    }

    if channels == 0 {
        return Err(Error::Invalid("the file says it has no channels".into()));
    }
    if channels > MOST_CHANNELS {
        return Err(Error::Unsupported(format!(
            "the file has {channels} channels, and up to {MOST_CHANNELS} are played"
        )));
    }
    if sample_rate == 0 {
        return Err(Error::Invalid("the file says its sample rate is 0".into()));
    }
    if stored_bits == 0 {
        return Err(Error::Invalid(
            "the file says its samples are of 0 bits".into(),
        ));
    }
    let sample_bytes = stored_bits.div_ceil(8) as usize;
    if frame_bytes != sample_bytes * channels as usize {
        return Err(Error::Invalid(format!(
            "the file says a frame is {frame_bytes} bytes, and {channels} channels of {stored_bits} bits are {}",
            sample_bytes * channels as usize
        )));
    }

    let encoding = if number == FLOAT {
        if stored_bits != 32 && stored_bits != 64 {
            return Err(Error::Unsupported(format!(
                "the file holds float of {stored_bits} bits, and float of 32 and 64 bits is played"
            )));
        }
        Encoding::Float
    } else {
        match sample_bytes {
            1 => Encoding::Unsigned,
            2..=4 => Encoding::Signed,
            _ => {
                return Err(Error::Unsupported(format!(
                    "the file holds samples of {stored_bits} bits, and up to 32 are played"
                )));
            }
        }
    };
    // The extensible header says how many of the stored bits are in use.
    // Where it says none, or more than there are, all are.
    let bits = match valid_bits {
        0 => stored_bits,
        valid => valid.min(stored_bits),
    };
    Ok(Format {
        encoding,
        channels,
        sample_rate,
        sample_bytes,
        bits,
    })
}
