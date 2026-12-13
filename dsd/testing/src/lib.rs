//! What the tests of the DSD decoder make their files with: DSD from a
//! signal worked out in the test, and a DSF file around it.
//!
//! Nothing here is part of the decoder. It is a crate of its own so that
//! the decoder's tests and the tests of the plugin in the host share it.

/// Makes DSD of a signal: one bit for each value, which are at the bits'
/// rate and within −1 to 1.
///
/// A sigma-delta modulator of the second order: the bit is the sign of
/// what two sums, one of the other, have gathered of the difference
/// between the signal and the bits so far. That pushes the error of having
/// one bit up and out of the range we hear. It is steady for signals up to
/// about 0.7 of full scale.
pub fn modulate(signal: impl IntoIterator<Item = f64>) -> Vec<bool> {
    let (mut first, mut second) = (0.0, 0.0);
    signal
        .into_iter()
        .map(|value| {
            let bit = second >= 0.0;
            let fed_back = if bit { 1.0 } else { -1.0 };
            first += value - fed_back;
            second += first - fed_back;
            bit
        })
        .collect()
}

/// A sine of `pitch` Hz at `level`, at `rate`, for `samples` values.
pub fn sine(rate: u32, pitch: f64, level: f64, samples: u64) -> impl Iterator<Item = f64> {
    let turn = 2.0 * std::f64::consts::PI * pitch / f64::from(rate);
    (0..samples).map(move |sample| level * (turn * sample as f64).sin())
}

/// The order of the bits in a byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bits {
    /// The first bit in time is the lowest: "bits per sample" is 1.
    LowestFirst,
    /// The first bit in time is the highest: "bits per sample" is 8.
    HighestFirst,
}

/// A DSF file to be written: the audio, and what the headers say of it.
/// What a header says can be changed after [`File::new`], for files that
/// break the rules.
pub struct File {
    /// One channel's bits after another's.
    pub channels: Vec<Vec<bool>>,
    pub rate: u32,
    pub bits: Bits,
    /// The ID3v2 tag at the end, when there is one.
    pub tag: Option<Vec<u8>>,
    pub version: u32,
    pub format_id: u32,
    pub channel_type: u32,
    /// The channel count the header states.
    pub channel_count: u32,
    pub block_size: u32,
    /// The "bits per sample" the header states.
    pub bits_per_sample: u32,
    /// The sample count the header states.
    pub sample_count: u64,
}

impl File {
    /// A file of these channels, which are of one length, with headers
    /// that say what is true of it.
    pub fn new(rate: u32, channels: Vec<Vec<bool>>, bits: Bits) -> Self {
        let count = channels.len() as u32;
        Self {
            sample_count: channels.first().map_or(0, Vec::len) as u64,
            channel_count: count,
            channel_type: match count {
                1 => 1,
                2 => 2,
                3 => 3,
                4 => 4,
                5 => 6,
                _ => 7,
            },
            channels,
            rate,
            bits,
            tag: None,
            version: 1,
            format_id: 0,
            block_size: 4096,
            bits_per_sample: match bits {
                Bits::LowestFirst => 1,
                Bits::HighestFirst => 8,
            },
        }
    }

    /// The audio as the data part holds it: a block of each channel in
    /// turn, the last filled out with zeroes.
    fn audio(&self) -> Vec<u8> {
        let packed: Vec<Vec<u8>> = self
            .channels
            .iter()
            .map(|bits| {
                bits.chunks(8)
                    .map(|byte| {
                        byte.iter().enumerate().fold(0, |byte, (place, bit)| {
                            let shift = match self.bits {
                                Bits::LowestFirst => place,
                                Bits::HighestFirst => 7 - place,
                            };
                            byte | u8::from(*bit) << shift
                        })
                    })
                    .collect()
            })
            .collect();
        let blocks = packed.first().map_or(0, Vec::len).div_ceil(4096);
        let mut audio = Vec::new();
        for block in 0..blocks {
            for channel in &packed {
                let from = block * 4096;
                let to = (from + 4096).min(channel.len());
                audio.extend_from_slice(&channel[from..to]);
                audio.resize(audio.len() + 4096 - (to - from), 0);
            }
        }
        audio
    }

    /// The file's bytes.
    pub fn bytes(&self) -> Vec<u8> {
        let audio = self.audio();
        let tag = self.tag.as_deref().unwrap_or_default();
        let tag_at = 28 + 52 + 12 + audio.len() as u64;
        let mut file = b"DSD ".to_vec();
        file.extend(28_u64.to_le_bytes());
        file.extend((tag_at + tag.len() as u64).to_le_bytes());
        file.extend(if tag.is_empty() { 0 } else { tag_at }.to_le_bytes());
        file.extend(b"fmt ");
        file.extend(52_u64.to_le_bytes());
        file.extend(self.version.to_le_bytes());
        file.extend(self.format_id.to_le_bytes());
        file.extend(self.channel_type.to_le_bytes());
        file.extend(self.channel_count.to_le_bytes());
        file.extend(self.rate.to_le_bytes());
        file.extend(self.bits_per_sample.to_le_bytes());
        file.extend(self.sample_count.to_le_bytes());
        file.extend(self.block_size.to_le_bytes());
        file.extend(0_u32.to_le_bytes());
        file.extend(b"data");
        file.extend((audio.len() as u64 + 12).to_le_bytes());
        file.extend(audio);
        file.extend(tag);
        file
    }
}

/// An ID3v2.3 tag holding a title and nothing else.
pub fn id3_title(title: &str) -> Vec<u8> {
    // A text frame: its name, its size, two flag bytes, then the encoding
    // (0 is Latin-1) and the text.
    let mut frame = b"TIT2".to_vec();
    frame.extend((title.len() as u32 + 1).to_be_bytes());
    frame.extend([0, 0, 0]);
    frame.extend(title.bytes());
    // The tag's size is written seven bits to a byte.
    let size = frame.len() as u32;
    let mut tag = b"ID3\x03\x00\x00".to_vec();
    tag.extend((0..4).rev().map(|byte| ((size >> (7 * byte)) & 0x7f) as u8));
    tag.extend(frame);
    tag
}
