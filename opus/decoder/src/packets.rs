//! Opus packets to samples.

use std::fmt;

use opuscule::{Decoder, MsDecoder, SampleRate};

/// Opus is always decoded at this rate, whatever was encoded.
pub const SAMPLE_RATE: u32 = 48_000;

/// The most frames one packet can hold: 120 milliseconds.
pub const MOST_FRAMES: usize = 5760;

/// How many frames a packet holds, from its first bytes (RFC 6716,
/// section 3.1). `None` for a packet that cannot be one.
pub fn packet_frames(packet: &[u8]) -> Option<usize> {
    let &toc = packet.first()?;
    let configuration = toc >> 3;
    // The length of one of the packet's Opus frames, at 48 kHz.
    let frame = match configuration {
        // SILK: 10, 20, 40 and 60 ms.
        0..=11 => [480, 960, 1920, 2880][usize::from(configuration & 3)],
        // Both: 10 and 20 ms.
        12..=15 => [480, 960][usize::from(configuration & 1)],
        // CELT: 2.5, 5, 10 and 20 ms.
        _ => [120, 240, 480, 960][usize::from(configuration & 3)],
    };
    let count = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => usize::from(packet.get(1)? & 0x3f),
    };
    let frames = frame * count;
    (count > 0 && frames <= MOST_FRAMES).then_some(frames)
}

/// How the channels of a stream are packed. A packet holds one or more Opus
/// streams of one or two channels each, the ones with two first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// How many Opus streams each packet holds.
    pub streams: usize,
    /// How many of them, from the first, hold two channels.
    pub coupled: usize,
    /// For each channel that is given out, which of the streams' channels
    /// it is, counted from the first stream; 255 for a silent one.
    pub mapping: Vec<u8>,
}

impl Layout {
    /// One channel in one stream.
    pub fn mono() -> Self {
        Self {
            streams: 1,
            coupled: 0,
            mapping: vec![0],
        }
    }

    /// Two channels in one stream.
    pub fn stereo() -> Self {
        Self {
            streams: 1,
            coupled: 1,
            mapping: vec![0, 1],
        }
    }
}

/// Why a packet, or a layout, cannot be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketError {
    /// The layout names streams or channels that it does not have.
    Layout,
    /// The packet is not one of this layout, or is damaged.
    Packet,
}

impl fmt::Display for PacketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Layout => "the channel layout is not one Opus has",
            Self::Packet => "an Opus packet is damaged",
        })
    }
}

impl std::error::Error for PacketError {}

/// Decodes the packets of a stream, in order. Each builds on those before.
pub struct PacketDecoder {
    layout: MsDecoder,
    decoders: Vec<Decoder>,
    channels: usize,
    /// Room for the longest packet, interleaved.
    samples: Vec<f32>,
}

impl PacketDecoder {
    pub fn new(layout: &Layout) -> Result<Self, PacketError> {
        let channels = layout.mapping.len();
        let layout = MsDecoder::new(channels, layout.streams, layout.coupled, &layout.mapping)
            .map_err(|_| PacketError::Layout)?;
        let mut decoder = Self {
            decoders: Vec::new(),
            layout,
            channels,
            samples: vec![0.0; MOST_FRAMES * channels],
        };
        decoder.reset();
        Ok(decoder)
    }

    /// Forgets the packets decoded so far, as before the first.
    pub fn reset(&mut self) {
        self.decoders = (0..self.layout.nb_streams())
            .map(|stream| Decoder::new(SampleRate::Hz48000, self.layout.stream_channels(stream)))
            .collect();
    }

    /// The samples of a packet, frame by frame with a frame's channels side
    /// by side. A packet that is refused leaves the decoder as it was.
    pub fn decode(&mut self, packet: &[u8]) -> Result<&[f32], PacketError> {
        // The decoder would take a packet of nothing for a lost one.
        if packet.is_empty() {
            return Err(PacketError::Packet);
        }
        let frames = self
            .layout
            .decode(&mut self.decoders, Some(packet), &mut self.samples, false)
            .map_err(|_| PacketError::Packet)?;
        Ok(&self.samples[..frames * self.channels])
    }

    /// What the decoders' arithmetic ended a packet with. An encoder ends
    /// with the same, which the standard's test streams hold for each
    /// packet, so it tells whether every bit was read as it was meant.
    pub fn final_range(&self) -> u32 {
        self.layout.final_range(&self.decoders)
    }
}
