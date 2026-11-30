//! A minimal FLAC writer, for building the streams the tests decode.
//!
//! It does not compress: the test says how each subframe is to be coded, and
//! the writer codes the samples that way. Its arithmetic and checksums are
//! written here and share nothing with the decoder's.

/// Writes bits, most significant first.
#[derive(Default)]
pub struct BitWriter {
    bytes: Vec<u8>,
    /// Bits of the byte being filled, and how many.
    current: u8,
    filled: u32,
}

impl BitWriter {
    pub fn unsigned(&mut self, value: u64, count: u32) {
        for bit in (0..count).rev() {
            self.current = (self.current << 1) | ((value >> bit) & 1) as u8;
            self.filled += 1;
            if self.filled == 8 {
                self.bytes.push(self.current);
                self.current = 0;
                self.filled = 0;
            }
        }
    }

    pub fn signed(&mut self, value: i64, count: u32) {
        self.unsigned(value as u64, count);
    }

    /// `zeros` zero bits and a one.
    pub fn unary(&mut self, zeros: u64) {
        for _ in 0..zeros {
            self.unsigned(0, 1);
        }
        self.unsigned(1, 1);
    }

    /// Fills the current byte with zero bits.
    pub fn align(&mut self) {
        if self.filled > 0 {
            self.unsigned(0, 8 - self.filled);
        }
    }

    pub fn into_bytes(mut self) -> Vec<u8> {
        self.align();
        self.bytes
    }
}

pub fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

pub fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// How the residual of a predicted subframe is coded. Every partition is
/// coded the same way.
#[derive(Clone, Copy)]
pub struct Residual {
    /// Rice parameters of five bits instead of four.
    pub wide_parameters: bool,
    pub partition_order: u32,
    pub partitions: Partition,
}

#[derive(Clone, Copy)]
pub enum Partition {
    /// Rice coded with this parameter.
    Rice(u32),
    /// Escaped: each residual stored in this many bits.
    Escaped(u32),
}

impl Default for Residual {
    fn default() -> Self {
        Self {
            wide_parameters: false,
            partition_order: 0,
            partitions: Partition::Rice(3),
        }
    }
}

/// How a subframe is coded.
#[derive(Clone)]
pub enum Coding {
    /// One value for the whole block. The channel's first sample is used.
    Constant,
    Verbatim,
    Fixed {
        order: usize,
        residual: Residual,
    },
    Linear {
        /// The first applies to the sample just before.
        coefficients: Vec<i64>,
        precision: u32,
        shift: u32,
        residual: Residual,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stereo {
    Independent,
    LeftSide,
    SideRight,
    MidSide,
}

/// One frame to write.
#[derive(Clone)]
pub struct Frame {
    /// True to mark the stream as having a variable block size, in which
    /// case `number` is the frame's first sample.
    pub variable_block_size: bool,
    pub number: u64,
    /// The samples the frame is to decode to, one vector per channel.
    pub channels: Vec<Vec<i64>>,
    /// The bit depth of the samples.
    pub bits_per_sample: u32,
    /// Whether the header states the bit depth or refers to the stream
    /// information. Only 8, 12, 16, 20, 24 and 32 can be stated.
    pub state_bit_depth: bool,
    /// The sample rate the header states; none to refer to the stream
    /// information.
    pub sample_rate: Option<u32>,
    pub stereo: Stereo,
    /// The coding of every subframe.
    pub coding: Coding,
    /// Low bits of every sample that are zero and stored as wasted bits.
    pub wasted_bits: u32,
}

impl Frame {
    /// A frame of verbatim subframes holding `channels`, numbered `number`
    /// among the frames.
    pub fn verbatim(number: u64, bits_per_sample: u32, channels: Vec<Vec<i64>>) -> Self {
        Self {
            variable_block_size: false,
            number,
            channels,
            bits_per_sample,
            state_bit_depth: false,
            sample_rate: None,
            stereo: Stereo::Independent,
            coding: Coding::Verbatim,
            wasted_bits: 0,
        }
    }

    pub fn block_size(&self) -> usize {
        self.channels[0].len()
    }

    /// The frame's bytes, checksums included.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.header();
        bytes.push(crc8(&bytes));

        let mut body = BitWriter::default();
        for (samples, bits) in self.stored_channels() {
            write_subframe(&mut body, &self.coding, self.wasted_bits, bits, &samples);
        }
        bytes.extend(body.into_bytes());
        bytes.extend(crc16(&bytes).to_be_bytes());
        bytes
    }

    /// The header without its checksum.
    fn header(&self) -> Vec<u8> {
        let block_size = self.block_size() as u32;
        let (block_size_code, block_size_tail): (u8, Vec<u8>) = match block_size {
            192 => (1, vec![]),
            576 | 1152 | 2304 | 4608 => (2 + (block_size / 576).trailing_zeros() as u8, vec![]),
            size if size.is_power_of_two() && (256..=32768).contains(&size) => {
                (8 + (size / 256).trailing_zeros() as u8, vec![])
            }
            size if size <= 256 => (6, vec![(size - 1) as u8]),
            size => (7, ((size - 1) as u16).to_be_bytes().to_vec()),
        };
        let (sample_rate_code, sample_rate_tail): (u8, Vec<u8>) = match self.sample_rate {
            None => (0, vec![]),
            Some(44_100) => (9, vec![]),
            Some(48_000) => (10, vec![]),
            Some(rate) => (13, (rate as u16).to_be_bytes().to_vec()),
        };
        let channel_code = match self.stereo {
            Stereo::Independent => self.channels.len() as u8 - 1,
            Stereo::LeftSide => 8,
            Stereo::SideRight => 9,
            Stereo::MidSide => 10,
        };
        let bit_depth_code = match (self.state_bit_depth, self.bits_per_sample) {
            (false, _) => 0,
            (true, 8) => 1,
            (true, 12) => 2,
            (true, 16) => 4,
            (true, 20) => 5,
            (true, 24) => 6,
            (true, 32) => 7,
            (true, bits) => panic!("a frame header cannot state a bit depth of {bits}"),
        };

        let mut header = vec![
            0xff,
            0xf8 | u8::from(self.variable_block_size),
            (block_size_code << 4) | sample_rate_code,
            (channel_code << 4) | (bit_depth_code << 1),
        ];
        header.extend(coded_number(self.number));
        header.extend(block_size_tail);
        header.extend(sample_rate_tail);
        header
    }

    /// The channels as they are stored, each with its bit depth: the side
    /// channel of a stereo pair has one bit more.
    fn stored_channels(&self) -> Vec<(Vec<i64>, u32)> {
        let bits = self.bits_per_sample;
        if self.stereo == Stereo::Independent {
            return self
                .channels
                .iter()
                .map(|channel| (channel.clone(), bits))
                .collect();
        }
        let (left, right) = (&self.channels[0], &self.channels[1]);
        let side: Vec<i64> = left.iter().zip(right).map(|(l, r)| l - r).collect();
        match self.stereo {
            Stereo::LeftSide => vec![(left.clone(), bits), (side, bits + 1)],
            Stereo::SideRight => vec![(side, bits + 1), (right.clone(), bits)],
            _ => {
                let mid = left.iter().zip(right).map(|(l, r)| (l + r) >> 1).collect();
                vec![(mid, bits), (side, bits + 1)]
            }
        }
    }
}

/// A number coded like UTF-8, extended to seven bytes.
pub fn coded_number(number: u64) -> Vec<u8> {
    if number < 0x80 {
        return vec![number as u8];
    }
    let length = (2..=7u32)
        .find(|length| number < 1 << (5 * length + 1))
        .expect("a number of at most 36 bits");
    let mut bytes = Vec::new();
    let lead = !(0xffu32 >> length) as u8;
    bytes.push(lead | (number >> (6 * (length - 1))) as u8);
    for index in (0..length - 1).rev() {
        bytes.push(0x80 | ((number >> (6 * index)) & 0x3f) as u8);
    }
    bytes
}

fn write_subframe(
    writer: &mut BitWriter,
    coding: &Coding,
    wasted: u32,
    bits: u32,
    samples: &[i64],
) {
    let kind = match coding {
        Coding::Constant => 0,
        Coding::Verbatim => 1,
        Coding::Fixed { order, .. } => 8 + *order as u64,
        Coding::Linear { coefficients, .. } => 31 + coefficients.len() as u64,
    };
    writer.unsigned(0, 1);
    writer.unsigned(kind, 6);
    if wasted > 0 {
        writer.unsigned(1, 1);
        writer.unary(u64::from(wasted) - 1);
    } else {
        writer.unsigned(0, 1);
    }
    let bits = bits - wasted;
    let samples: Vec<i64> = samples.iter().map(|sample| sample >> wasted).collect();

    match coding {
        Coding::Constant => writer.signed(samples[0], bits),
        Coding::Verbatim => {
            for &sample in &samples {
                writer.signed(sample, bits);
            }
        }
        Coding::Fixed { order, residual } => {
            for &sample in &samples[..*order] {
                writer.signed(sample, bits);
            }
            let residuals: Vec<i64> = (*order..samples.len())
                .map(|index| {
                    let s = |back: usize| samples[index - back];
                    let prediction = match order {
                        0 => 0,
                        1 => s(1),
                        2 => 2 * s(1) - s(2),
                        3 => 3 * s(1) - 3 * s(2) + s(3),
                        4 => 4 * s(1) - 6 * s(2) + 4 * s(3) - s(4),
                        // An order the format reserves, which a test writes to
                        // show that the decoder refuses it.
                        _ => 0,
                    };
                    samples[index] - prediction
                })
                .collect();
            write_residual(writer, residual, *order, samples.len(), &residuals);
        }
        Coding::Linear {
            coefficients,
            precision,
            shift,
            residual,
        } => {
            let order = coefficients.len();
            for &sample in &samples[..order] {
                writer.signed(sample, bits);
            }
            writer.unsigned(u64::from(*precision) - 1, 4);
            writer.unsigned(u64::from(*shift), 5);
            for &coefficient in coefficients {
                writer.signed(coefficient, *precision);
            }
            let residuals: Vec<i64> = (order..samples.len())
                .map(|index| {
                    let sum: i64 = coefficients
                        .iter()
                        .enumerate()
                        .map(|(back, coefficient)| coefficient * samples[index - 1 - back])
                        .sum();
                    samples[index] - (sum >> shift)
                })
                .collect();
            write_residual(writer, residual, order, samples.len(), &residuals);
        }
    }
}

fn write_residual(
    writer: &mut BitWriter,
    residual: &Residual,
    order: usize,
    block_size: usize,
    residuals: &[i64],
) {
    let parameter_bits = if residual.wide_parameters { 5 } else { 4 };
    writer.unsigned(u64::from(residual.wide_parameters), 2);
    writer.unsigned(u64::from(residual.partition_order), 4);
    let partition_size = block_size >> residual.partition_order;
    let mut rest = residuals;
    for partition in 0..1usize << residual.partition_order {
        let length = if partition == 0 {
            partition_size - order
        } else {
            partition_size
        };
        let (values, after) = rest.split_at(length);
        rest = after;
        match residual.partitions {
            Partition::Rice(parameter) => {
                writer.unsigned(u64::from(parameter), parameter_bits);
                for &value in values {
                    let folded = ((value << 1) ^ (value >> 63)) as u64;
                    writer.unary(folded >> parameter);
                    writer.unsigned(folded, parameter);
                }
            }
            Partition::Escaped(bits) => {
                writer.unsigned((1 << parameter_bits) - 1, parameter_bits);
                writer.unsigned(u64::from(bits), 5);
                for &value in values {
                    writer.signed(value, bits);
                }
            }
        }
    }
}

/// The fields of a `STREAMINFO` block.
#[derive(Clone)]
pub struct StreamInfoFields {
    pub min_block_size: u16,
    pub max_block_size: u16,
    pub min_frame_size: u32,
    pub max_frame_size: u32,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits_per_sample: u32,
    pub total_samples: u64,
    pub md5: [u8; 16],
}

impl StreamInfoFields {
    /// 44.1 kHz with the given layout, a block size of 16 and no length.
    pub fn new(channels: u32, bits_per_sample: u32) -> Self {
        Self {
            min_block_size: 16,
            max_block_size: 16,
            min_frame_size: 0,
            max_frame_size: 0,
            sample_rate: 44_100,
            channels,
            bits_per_sample,
            total_samples: 0,
            md5: [0; 16],
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(self.min_block_size.to_be_bytes());
        bytes.extend(self.max_block_size.to_be_bytes());
        bytes.extend(&self.min_frame_size.to_be_bytes()[1..]);
        bytes.extend(&self.max_frame_size.to_be_bytes()[1..]);
        let packed = (u64::from(self.sample_rate) << 44)
            | (u64::from(self.channels - 1) << 41)
            | (u64::from(self.bits_per_sample - 1) << 36)
            | self.total_samples;
        bytes.extend(packed.to_be_bytes());
        bytes.extend(self.md5);
        bytes
    }
}

pub const STREAMINFO: u8 = 0;
pub const PADDING: u8 = 1;
pub const APPLICATION: u8 = 2;
pub const SEEKTABLE: u8 = 3;
pub const VORBIS_COMMENT: u8 = 4;
pub const CUESHEET: u8 = 5;
pub const PICTURE: u8 = 6;

/// The body of a `VORBIS_COMMENT` block holding these comments, each given
/// as its bytes, `FIELD=value`.
pub fn comments_block(comments: &[&[u8]]) -> Vec<u8> {
    let vendor = b"softaux test writer";
    let mut body = Vec::new();
    body.extend((vendor.len() as u32).to_le_bytes());
    body.extend(vendor);
    body.extend((comments.len() as u32).to_le_bytes());
    for comment in comments {
        body.extend((comment.len() as u32).to_le_bytes());
        body.extend(*comment);
    }
    body
}

/// The body of a `PICTURE` block.
pub fn picture_block(
    picture_type: u32,
    media_type: &str,
    description: &str,
    data: &[u8],
) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(picture_type.to_be_bytes());
    body.extend((media_type.len() as u32).to_be_bytes());
    body.extend(media_type.as_bytes());
    body.extend((description.len() as u32).to_be_bytes());
    body.extend(description.as_bytes());
    // Width, height, colour depth, number of colours.
    body.extend([0u8; 16]);
    body.extend((data.len() as u32).to_be_bytes());
    body.extend(data);
    body
}

/// The body of a `SEEKTABLE` block with these points: sample, offset and
/// samples in the frame.
pub fn seek_table_block(points: &[(u64, u64, u16)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (sample, offset, samples) in points {
        body.extend(sample.to_be_bytes());
        body.extend(offset.to_be_bytes());
        body.extend(samples.to_be_bytes());
    }
    body
}

/// One metadata block with its header. `declared_length` overrides the
/// length the header states.
pub fn metadata_block(
    last: bool,
    block_type: u8,
    body: &[u8],
    declared_length: Option<u32>,
) -> Vec<u8> {
    let length = declared_length.unwrap_or(body.len() as u32);
    let mut bytes = vec![block_type | if last { 0x80 } else { 0 }];
    bytes.extend(&length.to_be_bytes()[1..]);
    bytes.extend(body);
    bytes
}

/// A whole stream: the marker, the stream information, further metadata
/// blocks by type and body, and the frames.
pub fn stream(info: &StreamInfoFields, blocks: &[(u8, Vec<u8>)], frames: &[Frame]) -> Vec<u8> {
    let mut bytes = b"fLaC".to_vec();
    bytes.extend(metadata_block(
        blocks.is_empty(),
        STREAMINFO,
        &info.to_bytes(),
        None,
    ));
    for (index, (block_type, body)) in blocks.iter().enumerate() {
        bytes.extend(metadata_block(
            index + 1 == blocks.len(),
            *block_type,
            body,
            None,
        ));
    }
    for frame in frames {
        bytes.extend(frame.to_bytes());
    }
    bytes
}

/// Samples for tests: a repeatable sequence that stays within `bits` bits
/// and moves smoothly enough for small residuals.
pub fn samples(seed: u64, count: usize, bits: u32) -> Vec<i64> {
    let limit = (1i64 << (bits - 1)) - 1;
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut value = 0i64;
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let step = ((state >> 59) as i64) - 16;
            value = (value + step).clamp(-limit - 1, limit);
            value
        })
        .collect()
}
