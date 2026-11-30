//! Decoding one frame: its header, its subframes and its checksums.

use crate::bits::{BitReader, OutOfData};
use crate::crc::{crc8, crc16};
use crate::metadata::StreamInfo;

/// Why a frame could not be decoded from the bytes given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// The bytes end before the frame does. With more of the stream the
    /// frame may decode.
    NeedMore,
    /// The bytes are not a valid frame. The text says what was wrong.
    Invalid(&'static str),
}

impl From<OutOfData> for FrameError {
    fn from(_: OutOfData) -> Self {
        FrameError::NeedMore
    }
}

/// How the channels of a frame are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelAssignment {
    /// This many channels, each stored as itself.
    Independent(u32),
    /// Left, and the difference left minus right.
    LeftSide,
    /// The difference left minus right, and right.
    SideRight,
    /// The average of left and right, and their difference.
    MidSide,
}

impl ChannelAssignment {
    pub fn channels(self) -> u32 {
        match self {
            ChannelAssignment::Independent(channels) => channels,
            _ => 2,
        }
    }
}

/// What a frame's header says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameHeader {
    /// Samples per channel in the frame.
    pub block_size: u32,
    /// None when the header refers to the stream information.
    pub sample_rate: Option<u32>,
    pub channels: ChannelAssignment,
    /// None when the header refers to the stream information.
    pub bits_per_sample: Option<u32>,
    /// True for a stream with a variable block size, where `number` counts
    /// samples; false where it counts frames.
    pub variable_block_size: bool,
    /// The frame's first sample, or the frame's number, by
    /// `variable_block_size`.
    pub number: u64,
    /// Length of the header in bytes, with its checksum.
    pub length: usize,
}

impl FrameHeader {
    /// The number of the frame's first sample, in a stream whose frames all
    /// hold `fixed_block_size` samples except the last. Not meaningful for a
    /// frame that counts frames in a stream whose block size varies, which
    /// old encoders wrote.
    pub fn first_sample(&self, fixed_block_size: u32) -> u64 {
        if self.variable_block_size {
            self.number
        } else {
            self.number * u64::from(fixed_block_size)
        }
    }
}

/// The largest frame header: 4 fixed bytes, 7 of number, 2 of block size,
/// 2 of sample rate, 1 of checksum.
pub(crate) const MAX_HEADER_LENGTH: usize = 16;

/// Reads the number that follows the fixed part of the header, coded like
/// UTF-8 extended to seven bytes. Returns it with its length.
fn coded_number(data: &[u8], max_length: usize) -> Result<(u64, usize), FrameError> {
    let first = *data.first().ok_or(FrameError::NeedMore)?;
    let length = match first.leading_ones() {
        0 => 1,
        1 => return Err(FrameError::Invalid("the coded number starts mid-sequence")),
        ones => ones as usize,
    };
    if length > max_length {
        return Err(FrameError::Invalid("the coded number is too long"));
    }
    let mut number = if length == 1 {
        u64::from(first)
    } else {
        // A first byte of 0xfe has no value bits of its own.
        u64::from(first) & (0x7f >> length)
    };
    for index in 1..length {
        let byte = *data.get(index).ok_or(FrameError::NeedMore)?;
        if byte & 0xc0 != 0x80 {
            return Err(FrameError::Invalid("the coded number has a malformed byte"));
        }
        number = (number << 6) | u64::from(byte & 0x3f);
    }
    Ok((number, length))
}

/// Parses the frame header at the start of `data`.
pub fn parse_frame_header(data: &[u8]) -> Result<FrameHeader, FrameError> {
    if data.len() < 4 {
        return Err(FrameError::NeedMore);
    }
    if data[0] != 0xff || data[1] & 0xfe != 0xf8 {
        return Err(FrameError::Invalid("no frame starts here"));
    }
    let variable_block_size = data[1] & 1 != 0;
    let block_size_bits = data[2] >> 4;
    let sample_rate_bits = data[2] & 0x0f;
    let channel_bits = data[3] >> 4;
    let bit_depth_bits = (data[3] >> 1) & 0x07;
    if data[3] & 1 != 0 {
        return Err(FrameError::Invalid("a reserved bit of the header is set"));
    }

    let channels = match channel_bits {
        0..=7 => ChannelAssignment::Independent(u32::from(channel_bits) + 1),
        8 => ChannelAssignment::LeftSide,
        9 => ChannelAssignment::SideRight,
        10 => ChannelAssignment::MidSide,
        _ => {
            return Err(FrameError::Invalid(
                "the header uses a reserved channel assignment",
            ));
        }
    };
    let bits_per_sample = match bit_depth_bits {
        0 => None,
        1 => Some(8),
        2 => Some(12),
        4 => Some(16),
        5 => Some(20),
        6 => Some(24),
        7 => Some(32),
        _ => return Err(FrameError::Invalid("the header uses a reserved bit depth")),
    };

    let (number, number_length) =
        coded_number(&data[4..], if variable_block_size { 7 } else { 6 })?;
    let mut position = 4 + number_length;
    let mut trailing = |bytes: usize| -> Result<u32, FrameError> {
        let field = data
            .get(position..position + bytes)
            .ok_or(FrameError::NeedMore)?;
        position += bytes;
        Ok(field
            .iter()
            .fold(0, |value, &byte| (value << 8) | u32::from(byte)))
    };

    let block_size = match block_size_bits {
        0 => return Err(FrameError::Invalid("the header uses a reserved block size")),
        1 => 192,
        2..=5 => 576 << (block_size_bits - 2),
        6 => trailing(1)? + 1,
        7 => trailing(2)? + 1,
        _ => 256 << (block_size_bits - 8),
    };
    let sample_rate = match sample_rate_bits {
        0 => None,
        1 => Some(88_200),
        2 => Some(176_400),
        3 => Some(192_000),
        4 => Some(8_000),
        5 => Some(16_000),
        6 => Some(22_050),
        7 => Some(24_000),
        8 => Some(32_000),
        9 => Some(44_100),
        10 => Some(48_000),
        11 => Some(96_000),
        12 => Some(trailing(1)? * 1000),
        13 => Some(trailing(2)?),
        14 => Some(trailing(2)? * 10),
        _ => {
            return Err(FrameError::Invalid(
                "the header uses a forbidden sample rate",
            ));
        }
    };

    let stored = *data.get(position).ok_or(FrameError::NeedMore)?;
    if crc8(&data[..position]) != stored {
        return Err(FrameError::Invalid("the header checksum does not match"));
    }
    Ok(FrameHeader {
        block_size,
        sample_rate,
        channels,
        bits_per_sample,
        variable_block_size,
        number,
        length: position + 1,
    })
}

/// The samples of one decoded frame.
#[derive(Debug, Default)]
pub struct Block {
    /// One buffer per channel. Each is at least `length` long.
    channels: Vec<Vec<i64>>,
    /// The samples from `start` to `length` are the block's. The ones before
    /// `start` were decoded only to get to these, after a seek.
    start: usize,
    length: usize,
    /// The position in the stream of the sample at index 0.
    first_sample: u64,
}

impl Block {
    /// Samples per channel.
    pub fn len(&self) -> usize {
        self.length - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.length == self.start
    }

    pub fn channels(&self) -> usize {
        self.channels.len()
    }

    /// The samples of one channel, as the integers the file encodes.
    pub fn channel(&self, channel: usize) -> &[i64] {
        &self.channels[channel][self.start..self.length]
    }

    /// The position in the stream of the block's first sample.
    pub fn first_sample(&self) -> u64 {
        self.first_sample + self.start as u64
    }

    /// Drops samples from the front of the block.
    pub(crate) fn skip(&mut self, samples: usize) {
        self.start = (self.start + samples).min(self.length);
    }

    /// Places the block in the stream and cuts it to at most `length`
    /// samples.
    pub(crate) fn place(&mut self, first_sample: u64, length: usize) {
        self.first_sample = first_sample;
        self.length = self.length.min(length);
    }

    /// Makes the block `length` samples of silence in each of `channels`
    /// channels.
    pub(crate) fn silence(&mut self, channels: usize, length: usize) {
        self.prepare(channels, length);
        for channel in &mut self.channels {
            channel[..length].fill(0);
        }
    }

    fn prepare(&mut self, channels: usize, length: usize) {
        self.channels.resize_with(channels, Vec::new);
        for channel in &mut self.channels {
            if channel.len() < length {
                channel.resize(length, 0);
            }
        }
        self.start = 0;
        self.length = length;
    }
}

/// Decodes the frame at the start of `data` into `block` and returns the
/// frame's header.
///
/// The frame must agree with the stream information on sample rate, channel
/// count and bit depth.
pub(crate) fn decode_frame(
    data: &[u8],
    stream: &StreamInfo,
    block: &mut Block,
) -> Result<FrameHeader, (FrameError, Option<FrameHeader>)> {
    let header = parse_frame_header(data).map_err(|error| (error, None))?;
    match decode_body(data, &header, stream, block) {
        Ok(length) => Ok(FrameHeader { length, ..header }),
        Err(error) => Err((error, Some(header))),
    }
}

/// Decodes what follows the header. Returns the length of the whole frame.
fn decode_body(
    data: &[u8],
    header: &FrameHeader,
    stream: &StreamInfo,
    block: &mut Block,
) -> Result<usize, FrameError> {
    if header
        .sample_rate
        .is_some_and(|rate| rate != stream.sample_rate)
    {
        return Err(FrameError::Invalid(
            "the frame's sample rate differs from the stream's",
        ));
    }
    if header.channels.channels() != stream.channels {
        return Err(FrameError::Invalid(
            "the frame's channel count differs from the stream's",
        ));
    }
    if header
        .bits_per_sample
        .is_some_and(|bits| bits != stream.bits_per_sample)
    {
        return Err(FrameError::Invalid(
            "the frame's bit depth differs from the stream's",
        ));
    }

    let length = header.block_size as usize;
    let channels = stream.channels as usize;
    block.prepare(channels, length);

    let mut reader = BitReader::new(&data[header.length..]);
    for (index, samples) in block.channels.iter_mut().enumerate() {
        // The side channel is a difference, which needs one bit more.
        let side = matches!(
            (header.channels, index),
            (ChannelAssignment::LeftSide, 1)
                | (ChannelAssignment::SideRight, 0)
                | (ChannelAssignment::MidSide, 1)
        );
        let bits = stream.bits_per_sample + u32::from(side);
        decode_subframe(&mut reader, bits, &mut samples[..length])?;
    }
    if reader.align()? != 0 {
        return Err(FrameError::Invalid(
            "the padding after the subframes is not zero",
        ));
    }
    let checked = header.length + reader.bytes_consumed();
    let stored = reader.unsigned(16)? as u16;
    if crc16(&data[..checked]) != stored {
        return Err(FrameError::Invalid("the frame checksum does not match"));
    }

    if let [first, second] = &mut block.channels[..] {
        let (first, second) = (&mut first[..length], &mut second[..length]);
        match header.channels {
            ChannelAssignment::Independent(_) => {}
            ChannelAssignment::LeftSide => {
                for (left, side) in first.iter().zip(second) {
                    *side = left.wrapping_sub(*side);
                }
            }
            ChannelAssignment::SideRight => {
                for (side, right) in first.iter_mut().zip(second.iter()) {
                    *side = side.wrapping_add(*right);
                }
            }
            ChannelAssignment::MidSide => {
                for (mid, side) in first.iter_mut().zip(second) {
                    // The mid channel was stored halved; the bit lost is the
                    // low bit of the side channel.
                    let sum = (*mid << 1) | (*side & 1);
                    let difference = *side;
                    *mid = sum.wrapping_add(difference) >> 1;
                    *side = sum.wrapping_sub(difference) >> 1;
                }
            }
        }
    }
    Ok(checked + 2)
}

fn decode_subframe(
    reader: &mut BitReader<'_>,
    bits: u32,
    samples: &mut [i64],
) -> Result<(), FrameError> {
    if reader.unsigned(1)? != 0 {
        return Err(FrameError::Invalid(
            "a subframe starts with a set padding bit",
        ));
    }
    let kind = reader.unsigned(6)? as u32;
    let wasted = if reader.unsigned(1)? != 0 {
        reader.unary()?.saturating_add(1)
    } else {
        0
    };
    if wasted >= bits {
        return Err(FrameError::Invalid(
            "a subframe has as many wasted bits as it has bits",
        ));
    }
    let bits = bits - wasted;

    match kind {
        0 => {
            let value = reader.signed(bits)?;
            samples.fill(value);
        }
        1 => {
            for sample in samples.iter_mut() {
                *sample = reader.signed(bits)?;
            }
        }
        8..=12 => {
            let order = (kind - 8) as usize;
            if order > samples.len() {
                return Err(FrameError::Invalid(
                    "a predictor's order exceeds the block size",
                ));
            }
            for sample in &mut samples[..order] {
                *sample = reader.signed(bits)?;
            }
            decode_residual(reader, order, samples)?;
            restore_fixed(order, samples);
        }
        32..=63 => {
            let order = (kind - 31) as usize;
            if order > samples.len() {
                return Err(FrameError::Invalid(
                    "a predictor's order exceeds the block size",
                ));
            }
            for sample in &mut samples[..order] {
                *sample = reader.signed(bits)?;
            }
            let precision = reader.unsigned(4)? as u32 + 1;
            if precision == 16 {
                return Err(FrameError::Invalid(
                    "a predictor uses the forbidden coefficient precision",
                ));
            }
            let shift = reader.signed(5)?;
            if shift < 0 {
                return Err(FrameError::Invalid("a predictor has a negative shift"));
            }
            let mut coefficients = [0i64; 32];
            for coefficient in &mut coefficients[..order] {
                *coefficient = reader.signed(precision)?;
            }
            decode_residual(reader, order, samples)?;
            restore_linear(&coefficients[..order], shift as u32, samples);
        }
        _ => return Err(FrameError::Invalid("a subframe is of a reserved kind")),
    }

    if wasted > 0 {
        for sample in samples.iter_mut() {
            *sample <<= wasted;
        }
    }
    Ok(())
}

/// Reads the residual of a predicted subframe into `samples[order..]`.
fn decode_residual(
    reader: &mut BitReader<'_>,
    order: usize,
    samples: &mut [i64],
) -> Result<(), FrameError> {
    let parameter_bits = match reader.unsigned(2)? {
        0 => 4,
        1 => 5,
        _ => return Err(FrameError::Invalid("a residual uses a reserved coding")),
    };
    let escape = (1 << parameter_bits) - 1;
    let partition_order = reader.unsigned(4)? as u32;
    let block_size = samples.len();
    if !block_size.is_multiple_of(1 << partition_order) {
        return Err(FrameError::Invalid(
            "a residual's partitions do not divide the block",
        ));
    }
    let partition_size = block_size >> partition_order;
    if partition_size < order {
        return Err(FrameError::Invalid(
            "a residual's first partition is shorter than the predictor's order",
        ));
    }

    let mut start = order;
    for partition in 0..1usize << partition_order {
        let end = (partition + 1) * partition_size;
        let residuals = &mut samples[start..end];
        let parameter = reader.unsigned(parameter_bits)? as u32;
        if parameter == escape {
            let bits = reader.unsigned(5)? as u32;
            for residual in residuals {
                *residual = reader.signed(bits)?;
            }
        } else {
            for residual in residuals {
                let quotient = u64::from(reader.unary()?);
                let folded = (quotient << parameter) | reader.unsigned(parameter)?;
                if folded > u64::from(u32::MAX) {
                    return Err(FrameError::Invalid("a residual does not fit 32 bits"));
                }
                *residual = (folded >> 1) as i64 ^ -((folded & 1) as i64);
            }
        }
        start = end;
    }
    Ok(())
}

/// Turns the residuals after the first `order` samples into samples, for one
/// of the five fixed predictors.
///
/// Sums wrap: a valid stream never overflows, and for an invalid one the
/// frame checksum has the last word.
fn restore_fixed(order: usize, samples: &mut [i64]) {
    for index in order..samples.len() {
        let previous = |back: usize| samples[index - back];
        let prediction = match order {
            0 => 0,
            1 => previous(1),
            2 => previous(1).wrapping_mul(2).wrapping_sub(previous(2)),
            3 => previous(1)
                .wrapping_mul(3)
                .wrapping_sub(previous(2).wrapping_mul(3))
                .wrapping_add(previous(3)),
            _ => previous(1)
                .wrapping_mul(4)
                .wrapping_sub(previous(2).wrapping_mul(6))
                .wrapping_add(previous(3).wrapping_mul(4))
                .wrapping_sub(previous(4)),
        };
        samples[index] = samples[index].wrapping_add(prediction);
    }
}

/// Turns the residuals after the warm-up samples into samples, for a linear
/// predictor. `coefficients[0]` applies to the sample just before.
fn restore_linear(coefficients: &[i64], shift: u32, samples: &mut [i64]) {
    let order = coefficients.len();
    for index in order..samples.len() {
        let history = &samples[index - order..index];
        let sum = coefficients
            .iter()
            .zip(history.iter().rev())
            .fold(0i64, |sum, (coefficient, sample)| {
                sum.wrapping_add(coefficient.wrapping_mul(*sample))
            });
        samples[index] = samples[index].wrapping_add(sum >> shift);
    }
}
