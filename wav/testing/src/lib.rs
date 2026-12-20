//! WAV files written from their parts, for the tests of the Softaux WAV
//! decoder.
//!
//! Written from the format's description and with none of the decoder's
//! code, so that the two do not agree by sharing a mistake. A file may be
//! given lengths that are wrong, chunks in any place and a format that
//! cannot be, since those are what the decoder is tested with.

use std::f64::consts::PI;

/// The format number of whole-number PCM, of float, and of the extensible
/// header that names its format further in.
pub const PCM: u16 = 1;
pub const FLOAT: u16 = 3;
pub const EXTENSIBLE: u16 = 0xFFFE;

/// What follows the format number in the sixteen bytes that name a format
/// in the extensible header.
pub const SUB_FORMAT_REST: [u8; 14] = [
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

/// What the extensible header adds.
#[derive(Debug, Clone)]
pub struct Extension {
    /// How many of a sample's bits are in use.
    pub valid_bits: u16,
    pub channel_mask: u32,
    /// The sixteen bytes that name the format.
    pub sub_format: [u8; 16],
}

/// A file's parts, each as it is written. Nothing is checked.
#[derive(Debug, Clone)]
pub struct File {
    pub format: u16,
    pub channels: u16,
    pub sample_rate: u32,
    /// The bytes of one frame.
    pub block_align: u16,
    pub bits: u16,
    pub extension: Option<Extension>,
    /// The audio's bytes.
    pub data: Vec<u8>,
    /// Chunks between the format and the audio, and after the audio: a
    /// name and what the chunk holds.
    pub before: Vec<([u8; 4], Vec<u8>)>,
    pub after: Vec<([u8; 4], Vec<u8>)>,
    /// The length the audio's chunk is said to have, where that is not
    /// its length.
    pub stated_data: Option<u32>,
    /// The same for the whole file.
    pub stated_riff: Option<u32>,
    /// Whether the format chunk is written, and before the audio.
    pub format_chunk: FormatChunk,
}

/// Where the format chunk is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatChunk {
    BeforeAudio,
    AfterAudio,
    Missing,
}

impl File {
    /// A file with the plain header.
    pub fn plain(format: u16, channels: u16, sample_rate: u32, bits: u16, data: Vec<u8>) -> Self {
        Self {
            format,
            channels,
            sample_rate,
            block_align: channels * bits.div_ceil(8),
            bits,
            extension: None,
            data,
            before: Vec::new(),
            after: Vec::new(),
            stated_data: None,
            stated_riff: None,
            format_chunk: FormatChunk::BeforeAudio,
        }
    }

    /// Whole-number PCM with the plain header.
    pub fn pcm(channels: u16, sample_rate: u32, bits: u16, data: Vec<u8>) -> Self {
        Self::plain(PCM, channels, sample_rate, bits, data)
    }

    /// Float with the plain header.
    pub fn float(channels: u16, sample_rate: u32, bits: u16, data: Vec<u8>) -> Self {
        Self::plain(FLOAT, channels, sample_rate, bits, data)
    }

    /// A file with the extensible header: samples stored in `bits`, of
    /// which `valid_bits` are in use, in the format numbered `format`.
    pub fn extensible(
        format: u16,
        channels: u16,
        sample_rate: u32,
        bits: u16,
        valid_bits: u16,
        data: Vec<u8>,
    ) -> Self {
        let mut sub_format = [0; 16];
        sub_format[..2].copy_from_slice(&format.to_le_bytes());
        sub_format[2..].copy_from_slice(&SUB_FORMAT_REST);
        Self {
            extension: Some(Extension {
                valid_bits,
                channel_mask: (1 << channels) - 1,
                sub_format,
            }),
            ..Self::plain(EXTENSIBLE, channels, sample_rate, bits, data)
        }
    }

    fn format_body(&self) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&self.format.to_le_bytes());
        body.extend_from_slice(&self.channels.to_le_bytes());
        body.extend_from_slice(&self.sample_rate.to_le_bytes());
        let byte_rate = self.sample_rate.wrapping_mul(u32::from(self.block_align));
        body.extend_from_slice(&byte_rate.to_le_bytes());
        body.extend_from_slice(&self.block_align.to_le_bytes());
        body.extend_from_slice(&self.bits.to_le_bytes());
        if let Some(extension) = &self.extension {
            body.extend_from_slice(&22_u16.to_le_bytes());
            body.extend_from_slice(&extension.valid_bits.to_le_bytes());
            body.extend_from_slice(&extension.channel_mask.to_le_bytes());
            body.extend_from_slice(&extension.sub_format);
        }
        body
    }

    /// The file.
    pub fn bytes(&self) -> Vec<u8> {
        let mut chunks = Vec::new();
        if self.format_chunk == FormatChunk::BeforeAudio {
            chunks.extend(chunk(b"fmt ", &self.format_body()));
        }
        for (name, body) in &self.before {
            chunks.extend(chunk(name, body));
        }
        let mut audio = chunk(b"data", &self.data);
        if let Some(stated) = self.stated_data {
            audio[4..8].copy_from_slice(&stated.to_le_bytes());
        }
        chunks.extend(audio);
        if self.format_chunk == FormatChunk::AfterAudio {
            chunks.extend(chunk(b"fmt ", &self.format_body()));
        }
        for (name, body) in &self.after {
            chunks.extend(chunk(name, body));
        }

        let mut file = b"RIFF".to_vec();
        let length = self.stated_riff.unwrap_or(chunks.len() as u32 + 4);
        file.extend_from_slice(&length.to_le_bytes());
        file.extend_from_slice(b"WAVE");
        file.extend(chunks);
        file
    }

    /// Where in the file the audio's bytes begin.
    pub fn data_at(&self) -> usize {
        let bytes = self.bytes();
        let chunk_at = bytes
            .windows(4)
            .position(|name| name == b"data")
            .expect("the file has an audio chunk");
        chunk_at + 8
    }
}

/// A chunk: its name, its length and what it holds, and a byte to make
/// that an even number of bytes.
pub fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut chunk = name.to_vec();
    chunk.extend_from_slice(&(body.len() as u32).to_le_bytes());
    chunk.extend_from_slice(body);
    if body.len() % 2 == 1 {
        chunk.push(0);
    }
    chunk
}

/// What a `LIST` chunk of the kind `INFO` holds: each entry a name and its
/// text, which is ended with a zero as programs write it.
pub fn info(entries: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut list = b"INFO".to_vec();
    for (name, text) in entries {
        let mut text = text.to_vec();
        text.push(0);
        list.extend(chunk(name, &text));
    }
    list
}

/// Whole numbers as samples of `bytes` bytes each, the lowest byte first.
/// A sample of one byte is written as WAV has it, with 128 added.
pub fn whole(values: &[i32], bytes: usize) -> Vec<u8> {
    let mut data = Vec::with_capacity(values.len() * bytes);
    for value in values {
        if bytes == 1 {
            data.push((value + 128) as u8);
        } else {
            data.extend_from_slice(&value.to_le_bytes()[..bytes]);
        }
    }
    data
}

/// Samples of 32-bit float.
pub fn float32(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// Samples of 64-bit float.
pub fn float64(values: &[f64]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// A sine of `pitch` Hz at `level` of full scale, as whole numbers of
/// `bits` bits: `frames` values at `sample_rate`.
pub fn sine(sample_rate: u32, pitch: f64, level: f64, bits: u32, frames: usize) -> Vec<i32> {
    let full = f64::from(1_u32 << (bits - 1)) - 1.0;
    (0..frames)
        .map(|frame| {
            let turn = 2.0 * PI * pitch * frame as f64 / f64::from(sample_rate);
            (turn.sin() * level * full).round() as i32
        })
        .collect()
}

/// Channels of the same length as one run of values, one for each channel
/// in turn, which is how a file holds them.
pub fn in_turn(channels: &[Vec<i32>]) -> Vec<i32> {
    let frames = channels.first().map_or(0, Vec::len);
    (0..frames)
        .flat_map(|frame| channels.iter().map(move |channel| channel[frame]))
        .collect()
}

/// An ID3v2.3 tag of text frames and one front cover.
pub fn id3_tag(text_frames: &[(&[u8; 4], &str)], cover: Option<(&str, &[u8])>) -> Vec<u8> {
    let mut body = Vec::new();
    let mut frame = |name: &[u8], data: &[u8]| {
        body.extend_from_slice(name);
        body.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(&[0, 0]);
        body.extend_from_slice(data);
    };
    for (name, text) in text_frames {
        let mut data = vec![0];
        data.extend_from_slice(text.as_bytes());
        frame(*name, &data);
    }
    if let Some((media_type, image)) = cover {
        let mut data = vec![0];
        data.extend_from_slice(media_type.as_bytes());
        data.extend_from_slice(&[0, 3, 0]);
        data.extend_from_slice(image);
        frame(b"APIC", &data);
    }
    // The tag's length is written seven bits to a byte.
    let length = body.len() as u32;
    let mut tag = vec![b'I', b'D', b'3', 3, 0, 0];
    tag.extend([21, 14, 7, 0].map(|shift| ((length >> shift) & 0x7F) as u8));
    tag.extend(body);
    tag
}
