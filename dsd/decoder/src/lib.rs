//! DSD recordings in DSF files for the Softaux DSD decoder plugin.
//!
//! DSD is audio of one bit, at 64 times the rate of a CD or a multiple of
//! that. This crate reads the DSF file around it ([`dsf`]), turns the bits
//! into PCM by filtering them and lowering the rate ([`convert`], with the
//! filters of [`filter`]), and reads the ID3 tag at the file's end.
//!
//! Two words are kept apart here. A sample is one bit of DSD in each
//! channel. A frame is one value of PCM in each channel, which is what the
//! player counts in.
//!
//! The crate uses no `unsafe` and has no dependency but the ID3 reader. It
//! is kept apart from the plugin so that it builds and is tested natively.

pub mod convert;
pub mod dsf;
pub mod filter;

use std::io::{self, Read, Seek, SeekFrom};

use convert::{Chain, Plan, SILENCE};
use dsf::{BLOCK, DSD64, Format};

pub use softaux_id3::{Picture, Tag};

/// A tag larger than this is passed over without being read.
const LARGEST_TAG: u64 = 32 * 1024 * 1024;

/// How many bytes of silence are run through the filters at a time, before
/// the audio and after it.
const SILENCE_AT_A_TIME: usize = 1024;

/// Why a file could not be opened or decoded.
#[derive(Debug)]
pub enum Error {
    /// Reading from the source failed.
    Io(io::Error),
    /// The file is a DSF file of a kind this crate does not play. The text
    /// names which.
    Unsupported(String),
    /// The file breaks the format's rules or is not a DSF file. The text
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

/// The PCM rate the bits are brought to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rate {
    /// 88,200 Hz: twice the rate of a CD.
    #[default]
    Twice,
    /// 176,400 Hz.
    FourTimes,
    /// 352,800 Hz.
    EightTimes,
}

impl Rate {
    pub fn hz(self) -> u32 {
        match self {
            Rate::Twice => 88_200,
            Rate::FourTimes => 176_400,
            Rate::EightTimes => 352_800,
        }
    }
}

/// What is known of a file's audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    /// The rate of the PCM the file is played as.
    pub sample_rate: u32,
    pub channels: u32,
    /// The length in frames at `sample_rate`: the file's samples divided by
    /// how far the rate is lowered, rounded up.
    pub frames: u64,
    /// Bits a second in each channel.
    pub dsd_rate: u32,
    /// The channels are left, right, centre and low frequency, which the
    /// player, knowing only that there are four, takes for the four
    /// corners.
    pub four_with_low: bool,
}

impl Info {
    /// What the kind of DSD is called: by how many times the rate of a CD
    /// its rate is.
    pub fn name(&self) -> &'static str {
        match self.dsd_rate / DSD64 {
            1 => "DSD64",
            2 => "DSD128",
            4 => "DSD256",
            _ => "DSD512",
        }
    }

    /// Bits a second in all channels.
    pub fn bit_rate(&self) -> u32 {
        self.dsd_rate.saturating_mul(self.channels)
    }
}

/// Whether a file is a DSF file: it is, when it begins as one. Reads its
/// first twelve bytes.
pub fn probe<R: Read + Seek>(source: &mut R) -> io::Result<bool> {
    Ok(dsf::begins(&read_at(source, 0, 12)?))
}

/// Reads up to `length` bytes from `position`: fewer only at the end of the
/// source.
fn read_at<R: Read + Seek>(source: &mut R, position: u64, length: usize) -> io::Result<Vec<u8>> {
    source.seek(SeekFrom::Start(position))?;
    let mut bytes = Vec::with_capacity(length);
    source.take(length as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// An open DSF file.
pub struct Dsf<R> {
    info: Info,
    tags: Vec<Tag>,
    pictures: Vec<Picture>,
    /// None when the file was opened for its tags only.
    audio: Option<Audio<R>>,
}

impl<R: Read + Seek> Dsf<R> {
    /// Opens a file: reads what comes before its audio, and its tag. With
    /// `tags_only` nothing more is read, then or later. The audio is given
    /// as PCM at `rate`.
    pub fn open(mut source: R, tags_only: bool, rate: Rate) -> Result<Self, Error> {
        let size = source.seek(SeekFrom::End(0))?;
        let start = read_at(&mut source, 0, dsf::START)?;
        let format = dsf::format(&start)?;

        let mut tags = Vec::new();
        let mut pictures = Vec::new();
        if let Some(at) = format.tag_at {
            if at > size {
                return Err(Error::Invalid(format!(
                    "the header places the tag at byte {at}, in a file of {size} bytes"
                )));
            }
            if size - at <= LARGEST_TAG {
                let tag = read_at(&mut source, at, (size - at) as usize)?;
                let read = softaux_id3::read_v2(&tag);
                tags = read.tags;
                pictures = read.pictures;
            }
        }

        let lowered_by = u64::from(format.rate / rate.hz());
        let info = Info {
            sample_rate: rate.hz(),
            channels: format.channels,
            frames: format.samples.div_ceil(lowered_by),
            dsd_rate: format.rate,
            four_with_low: format.channel_type == dsf::FOUR_WITH_LOW,
        };
        let audio = if tags_only {
            None
        } else {
            Some(Audio::new(source, size, &start, &format, rate)?)
        };
        Ok(Self {
            info,
            tags,
            pictures,
            audio,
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
        match &mut self.audio {
            Some(audio) => audio.read(frames),
            None => Ok(0),
        }
    }

    /// Goes to a frame, so that the next read begins with it, and gives the
    /// frame reached: the one asked for, or the end when that is before it.
    /// What follows is the same as when the file is played from its start.
    pub fn seek(&mut self, frame: u64) -> Result<u64, Error> {
        match &mut self.audio {
            Some(audio) => {
                let frame = frame.min(self.info.frames);
                audio.go_to(frame);
                Ok(frame)
            }
            None => Ok(0),
        }
    }
}

/// The audio of an open file, and where in it the conversion is.
struct Audio<R> {
    source: R,
    /// Where the first block is.
    data_at: u64,
    channels: usize,
    /// Bits in each channel.
    samples: u64,
    lowest_bit_first: bool,
    frames: u64,
    plan: Plan,
    /// The filters at work, for each channel.
    chains: Vec<Chain>,
    /// The next byte of each channel the chains are given, counted from
    /// the silence they are given before the audio.
    next: u64,
    /// How many of the next values the chains give are not part of what is
    /// played from here.
    passed_over: usize,
    /// The next frame to be given.
    frame: u64,
    /// The values the chains have given and that are yet to be handed
    /// over, for each channel.
    ready: Vec<Vec<f32>>,
    /// One block of every channel, as the file holds them, and which.
    blocks: Vec<u8>,
    blocks_held: Option<u64>,
    /// Room the bytes of one channel are laid out in for its chain.
    piece: Vec<u8>,
    /// Room the chains work in.
    scratch: Vec<f32>,
}

impl<R: Read + Seek> Audio<R> {
    fn new(
        mut source: R,
        size: u64,
        start: &[u8],
        format: &Format,
        rate: Rate,
    ) -> Result<Self, Error> {
        let data_header_at = dsf::HEADER as u64 + format.format_size;
        let stated = if format.format_size == dsf::USUAL_FORMAT as u64 {
            dsf::data(&start[(dsf::HEADER + dsf::USUAL_FORMAT).min(start.len())..])?
        } else {
            dsf::data(&read_at(&mut source, data_header_at, dsf::DATA_HEADER)?)?
        };
        let data_at = data_header_at + dsf::DATA_HEADER as u64;
        let there = stated.min(size.saturating_sub(data_at));

        // What the samples need: whole blocks of every channel, and of the
        // last block, which may be cut short, as far as the last channel's
        // bytes reach.
        let channels = format.channels as usize;
        let bytes = format.samples.div_ceil(8);
        let whole = bytes / BLOCK as u64;
        let over = bytes % BLOCK as u64;
        let mut needed = whole * (channels * BLOCK) as u64;
        if over > 0 {
            needed += ((channels - 1) * BLOCK) as u64 + over;
        }
        if there < needed {
            return Err(Error::Invalid(format!(
                "the file holds {there} bytes of audio, and its {} samples in {channels} channels need {needed}",
                format.samples
            )));
        }

        let plan = Plan::new(format.rate, rate.hz());
        let mut audio = Self {
            source,
            data_at,
            channels,
            samples: format.samples,
            lowest_bit_first: format.lowest_bit_first,
            frames: format.samples.div_ceil(u64::from(format.rate / rate.hz())),
            chains: Vec::new(),
            plan,
            next: 0,
            passed_over: 0,
            frame: 0,
            ready: vec![Vec::new(); channels],
            blocks: Vec::new(),
            blocks_held: None,
            piece: Vec::new(),
            scratch: Vec::new(),
        };
        audio.go_to(0);
        Ok(audio)
    }

    /// Sets the conversion up so that the next value handed over is that
    /// of `frame`.
    ///
    /// The chains start afresh, as if all before were silence, some way
    /// before the frame: far enough that by the frame, no value reaches
    /// back over that false silence. They are started where a value is
    /// made, so that every filter answers the same values as it does when
    /// the file is played from its start.
    fn go_to(&mut self, frame: u64) {
        self.chains = (0..self.channels).map(|_| Chain::new(&self.plan)).collect();
        for ready in &mut self.ready {
            ready.clear();
        }
        let before = self.plan.values_before() as u64;
        self.frame = frame;
        if frame <= before + 1 {
            // From the very start: the silence before the audio is real.
            self.next = 0;
            self.passed_over = (before + frame) as usize;
        } else {
            self.next = (frame - before - 1) * self.plan.bytes_a_value() as u64;
            self.passed_over = self.plan.reach();
        }
    }

    /// Gives the chains the next stretch of bytes: silence before the
    /// audio and after it, and otherwise the rest of a block.
    fn convert_more(&mut self) -> Result<(), Error> {
        let silence_before = self.plan.silence_before() as u64;
        let bytes = self.samples.div_ceil(8);
        let count = if self.next < silence_before {
            self.piece.clear();
            self.piece
                .resize((silence_before - self.next) as usize, SILENCE);
            for (chain, ready) in self.chains.iter_mut().zip(&mut self.ready) {
                chain.run(&self.plan, &self.piece, &mut self.scratch, ready);
            }
            self.piece.len()
        } else if self.next - silence_before >= bytes {
            self.piece.clear();
            self.piece.resize(SILENCE_AT_A_TIME, SILENCE);
            for (chain, ready) in self.chains.iter_mut().zip(&mut self.ready) {
                chain.run(&self.plan, &self.piece, &mut self.scratch, ready);
            }
            self.piece.len()
        } else {
            let byte = self.next - silence_before;
            let block = byte / BLOCK as u64;
            let within = (byte % BLOCK as u64) as usize;
            let count = (BLOCK - within).min((bytes - byte) as usize);
            self.hold(block)?;
            // The last byte may hold fewer than eight samples. What is
            // after them is silence, not what the file was filled out with.
            let last = self.samples % 8;
            let ends_here = byte + count as u64 == bytes && last != 0;
            for (channel, (chain, ready)) in self.chains.iter_mut().zip(&mut self.ready).enumerate()
            {
                let from = channel * BLOCK + within;
                self.piece.clear();
                self.piece
                    .extend_from_slice(&self.blocks[from..from + count]);
                if !self.lowest_bit_first {
                    for byte in &mut self.piece {
                        *byte = byte.reverse_bits();
                    }
                }
                if ends_here && let Some(byte) = self.piece.last_mut() {
                    let samples = (1_u8 << last) - 1;
                    *byte = *byte & samples | SILENCE & !samples;
                }
                chain.run(&self.plan, &self.piece, &mut self.scratch, ready);
            }
            count
        };
        self.next += count as u64;

        let passed = self.passed_over.min(self.ready[0].len());
        for ready in &mut self.ready {
            ready.drain(..passed);
        }
        self.passed_over -= passed;
        Ok(())
    }

    /// Reads one block of every channel, unless it is the one held.
    fn hold(&mut self, block: u64) -> Result<(), Error> {
        if self.blocks_held == Some(block) {
            return Ok(());
        }
        let length = self.channels * BLOCK;
        self.blocks_held = None;
        self.source
            .seek(SeekFrom::Start(self.data_at + block * length as u64))?;
        self.blocks.clear();
        (&mut self.source)
            .take(length as u64)
            .read_to_end(&mut self.blocks)?;
        // Only the last block can be cut short, and then past the samples.
        self.blocks.resize(length, 0);
        self.blocks_held = Some(block);
        Ok(())
    }

    fn read(&mut self, frames: &mut [f32]) -> Result<usize, Error> {
        let room = frames.len() / self.channels;
        let left = usize::try_from(self.frames - self.frame).unwrap_or(usize::MAX);
        let wanted = room.min(left);
        if wanted == 0 {
            return Ok(0);
        }
        while self.ready[0].is_empty() {
            self.convert_more()?;
        }
        let given = wanted.min(self.ready[0].len());
        for (channel, ready) in self.ready.iter_mut().enumerate() {
            for (frame, value) in ready.drain(..given).enumerate() {
                frames[frame * self.channels + channel] = value;
            }
        }
        self.frame += given as u64;
        Ok(given * self.channels)
    }
}
