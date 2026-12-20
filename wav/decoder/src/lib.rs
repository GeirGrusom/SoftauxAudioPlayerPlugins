//! Uncompressed audio in WAV files for the Softaux WAV decoder plugin.
//!
//! This crate reads the WAV file around the audio ([`riff`]), turns the
//! samples into 32-bit float ([`convert`]), and reads the file's tags: a
//! `LIST` chunk of the kind `INFO` ([`info`]) and an ID3 tag in a chunk of
//! its own.
//!
//! A frame is one sample in each channel, and what the player counts in.
//!
//! Places in the file are counted in 64 bits throughout, though a WAV file
//! cannot pass 4 GB: a file whose audio has no stated length runs to the
//! file's end, wherever that is.
//!
//! The crate uses no `unsafe` and has no dependency but the ID3 reader. It
//! is kept apart from the plugin so that it builds and is tested natively.

pub mod convert;
pub mod info;
pub mod riff;

use std::io::{self, Read, Seek, SeekFrom};

use riff::{CHUNK_HEADER, EXTENSIBLE_FORMAT, Encoding, Format, START};

pub use softaux_id3::{Picture, Tag};

/// An ID3 tag larger than this is passed over without being read.
const LARGEST_TAG: u64 = 32 * 1024 * 1024;

/// A `LIST` chunk larger than this is passed over without being read. The
/// tags are a few lines of text; a list this long is of something else.
const LARGEST_LIST: u64 = 1024 * 1024;

/// How many chunks are looked at before the search for more is given up:
/// far more than a file has, and few enough that a file made of nothing
/// but empty chunks is not read for long.
const MOST_CHUNKS: usize = 4096;

/// The most bytes of audio read from the source at a time.
const MOST_AT_ONCE: usize = 256 * 1024;

/// The lengths programs write for audio whose length they did not know
/// when they wrote the header: a recorder that was stopped hard, or one
/// that wrote to a pipe.
const NO_LENGTH: [u64; 2] = [0, 0xFFFF_FFFF];

/// Why a file could not be opened or decoded.
#[derive(Debug)]
pub enum Error {
    /// Reading from the source failed.
    Io(io::Error),
    /// The file is a WAV file of a kind this crate does not play. The text
    /// names which.
    Unsupported(String),
    /// The file breaks the format's rules or is not a WAV file. The text
    /// names what was wrong.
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

/// What is known of a file's audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub sample_rate: u32,
    pub channels: u32,
    /// The whole frames the file holds, which is fewer than its header
    /// says where the file was cut short.
    pub frames: u64,
    /// The bits of a sample that are in use.
    pub bits: u32,
    /// The samples are float, and not whole numbers.
    pub float: bool,
    /// Bits a second in all channels, as stored.
    pub bit_rate: u32,
}

/// Whether a file is a WAV file: it is, when it begins as one. Reads its
/// first twelve bytes.
pub fn probe<R: Read + Seek>(source: &mut R) -> io::Result<bool> {
    Ok(riff::begins(&read_at(source, 0, START)?))
}

/// Reads up to `length` bytes from `position`: fewer only at the end of the
/// source.
fn read_at<R: Read + Seek>(source: &mut R, position: u64, length: usize) -> io::Result<Vec<u8>> {
    source.seek(SeekFrom::Start(position))?;
    let mut bytes = Vec::with_capacity(length);
    source.take(length as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// An open WAV file.
pub struct Wav<R> {
    source: R,
    info: Info,
    format: Format,
    tags: Vec<Tag>,
    pictures: Vec<Picture>,
    /// Where the audio's first byte is.
    data_at: u64,
    /// The next frame to be given.
    frame: u64,
    /// False when the file was opened for its tags only.
    audio: bool,
    /// Room for the audio as the file stores it.
    stored: Vec<u8>,
}

impl<R: Read + Seek> Wav<R> {
    /// Opens a file: reads its format and its tags, which may be before
    /// the audio or after it. The audio is passed over by its length and
    /// not read. With `tags_only` none of it is read later either.
    pub fn open(mut source: R, tags_only: bool) -> Result<Self, Error> {
        let size = source.seek(SeekFrom::End(0))?;
        if !riff::begins(&read_at(&mut source, 0, START)?) {
            return Err(Error::Invalid("the file is not a WAV file".into()));
        }

        let mut format = None;
        // The audio's format, where it is, and how many bytes of it are
        // there.
        let mut data = None;
        let mut listed = Vec::new();
        let mut id3 = softaux_id3::Id3v2::default();
        let mut position = START as u64;
        // The length the file says it has, after `RIFF`, is not used: the
        // chunks are followed for as long as there are any.
        for _ in 0..MOST_CHUNKS {
            let header = read_at(&mut source, position, CHUNK_HEADER)?;
            if header.len() < CHUNK_HEADER {
                break;
            }
            let (name, length) = riff::chunk(&header);
            let body_at = position + CHUNK_HEADER as u64;
            let left = size.saturating_sub(body_at);
            // As much of the chunk as the file has.
            let there = length.min(left);
            match &name {
                b"fmt " if format.is_none() => {
                    let body = read_at(
                        &mut source,
                        body_at,
                        there.min(EXTENSIBLE_FORMAT as u64) as usize,
                    )?;
                    format = Some(riff::format(&body)?);
                }
                b"data" if data.is_none() => {
                    let Some(format) = format else {
                        return Err(Error::Invalid(
                            "the file's audio comes before its format".into(),
                        ));
                    };
                    if NO_LENGTH.contains(&length) {
                        // No length was written: the audio is the rest of
                        // the file.
                        data = Some((format, body_at, left));
                        break;
                    }
                    data = Some((format, body_at, there));
                }
                b"LIST" if (4..=LARGEST_LIST).contains(&there) => {
                    let body = read_at(&mut source, body_at, there as usize)?;
                    if body.starts_with(b"INFO") {
                        listed = info::tags(&body[4..]);
                    }
                }
                b"id3 " | b"ID3 " if there <= LARGEST_TAG => {
                    let tag = read_at(&mut source, body_at, there as usize)?;
                    id3 = softaux_id3::read_v2(&tag);
                }
                _ => {}
            }
            // A chunk of odd length is followed by one byte of nothing.
            position = body_at + length + length % 2;
            if position >= size {
                break;
            }
        }

        let Some((format, data_at, bytes)) = data else {
            return Err(Error::Invalid(match format {
                Some(_) => "the file has no audio".into(),
                None => "the file has no format".into(),
            }));
        };

        // The ID3 tag is the fuller of the two, and does not cut texts
        // short: a tag in both is taken from it.
        let mut tags = id3.tags;
        for tag in listed {
            if !tags.iter().any(|read| read.key == tag.key) {
                tags.push(tag);
            }
        }

        let frame_bytes = format.frame_bytes() as u64;
        let info = Info {
            sample_rate: format.sample_rate,
            channels: format.channels,
            // Part of a frame at the end is not played.
            frames: bytes / frame_bytes,
            bits: format.bits,
            float: format.encoding == Encoding::Float,
            bit_rate: u32::try_from(u64::from(format.sample_rate) * frame_bytes * 8)
                .unwrap_or(u32::MAX),
        };
        if !tags_only {
            source.seek(SeekFrom::Start(data_at))?;
        }
        Ok(Self {
            source,
            info,
            format,
            tags,
            pictures: id3.pictures,
            data_at,
            frame: 0,
            audio: !tags_only,
            stored: Vec::new(),
        })
    }

    pub fn info(&self) -> Info {
        self.info
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn pictures(&self) -> &[Picture] {
        &self.pictures
    }

    /// Fills `frames` with the next frames, one value for each channel in
    /// turn, and gives how many values were written: fewer than there is
    /// room for at any time, and none at the end, or when the file was
    /// opened for its tags only.
    pub fn read(&mut self, frames: &mut [f32]) -> Result<usize, Error> {
        if !self.audio {
            return Ok(0);
        }
        let channels = self.format.channels as usize;
        let frame_bytes = self.format.frame_bytes();
        let left = usize::try_from(self.info.frames - self.frame).unwrap_or(usize::MAX);
        let wanted = (frames.len() / channels)
            .min(left)
            .min((MOST_AT_ONCE / frame_bytes).max(1));
        if wanted == 0 {
            return Ok(0);
        }

        self.stored.resize(wanted * frame_bytes, 0);
        let mut filled = 0;
        while filled < self.stored.len() {
            match self.source.read(&mut self.stored[filled..]) {
                // The source ended before the length it had when the file
                // was opened: what there is, is what is played.
                Ok(0) => break,
                Ok(count) => filled += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error.into()),
            }
        }
        let read = filled / frame_bytes;
        let values = read * channels;
        convert::convert(
            self.format.encoding,
            self.format.sample_bytes,
            &self.stored[..read * frame_bytes],
            &mut frames[..values],
        );
        self.frame += read as u64;
        if read < wanted {
            // Nothing more can be read.
            self.frame = self.info.frames;
        }
        Ok(values)
    }

    /// Goes to a frame, so that the next read begins with it, and gives the
    /// frame reached: the one asked for, or the end when that is before it.
    /// A frame's place in the file follows from its number, so this reads
    /// nothing.
    pub fn seek(&mut self, frame: u64) -> Result<u64, Error> {
        if !self.audio {
            return Ok(0);
        }
        let frame = frame.min(self.info.frames);
        self.source.seek(SeekFrom::Start(
            self.data_at + frame * self.format.frame_bytes() as u64,
        ))?;
        self.frame = frame;
        Ok(frame)
    }
}
