//! The first packet of an Opus stream, `OpusHead` (RFC 7845, section 5.1).

use crate::Error;
use crate::packets::Layout;

/// What the packet begins with.
pub(crate) const MAGIC: &[u8; 8] = b"OpusHead";

/// The most channels a file with speaker positions has.
const MOST_CHANNELS: usize = 8;

/// For each number of channels, which of the file's channels each of the
/// player's is. The file has them in the order of Vorbis, with the centre
/// second and the low-frequency channel last; the player wants the order
/// of WAV: front left, front right, centre, low-frequency, back left, back
/// right, side left, side right, of those the layout has.
const TO_PLAYER_ORDER: [&[usize]; MOST_CHANNELS] = [
    &[0],
    &[0, 1],
    // Left, centre, right.
    &[0, 2, 1],
    // Front left and right, back left and right.
    &[0, 1, 2, 3],
    // Front left, centre, front right, back left, back right.
    &[0, 2, 1, 3, 4],
    // The same, and the low-frequency channel.
    &[0, 2, 1, 5, 3, 4],
    // Front left, centre, front right, side left, side right, back centre,
    // low-frequency.
    &[0, 2, 1, 6, 5, 3, 4],
    // Front left, centre, front right, side left, side right, back left,
    // back right, low-frequency.
    &[0, 2, 1, 7, 5, 6, 3, 4],
];

/// What the header says of the stream.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Head {
    /// How the packets hold the channels, with the channels in the
    /// player's order.
    pub layout: Layout,
    /// How many frames at the start of the decoded audio are not played.
    pub pre_skip: u16,
    /// What the samples are multiplied by.
    pub gain: f32,
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid(reason.into())
}

/// Reads the header packet.
pub(crate) fn parse(packet: &[u8]) -> Result<Head, Error> {
    if !packet.starts_with(MAGIC) {
        return Err(Error::Unsupported(
            "the file is not Opus: its first packet is not an Opus header".into(),
        ));
    }
    if packet.len() < 19 {
        return Err(invalid(format!(
            "the Opus header is cut off: {} bytes of at least 19",
            packet.len()
        )));
    }
    // The high four bits are the version that changes what the rest means.
    let version = packet[8];
    if version >> 4 != 0 {
        return Err(Error::Unsupported(format!(
            "the Opus header is of version {version}, which is not known"
        )));
    }
    let channels = usize::from(packet[9]);
    if channels == 0 {
        return Err(invalid("the Opus header says the file has no channels"));
    }
    let pre_skip = u16::from_le_bytes([packet[10], packet[11]]);
    // In steps of 1/256 dB.
    let gain_steps = i16::from_le_bytes([packet[16], packet[17]]);
    let gain = 10f32.powf(f32::from(gain_steps) / (256.0 * 20.0));

    let family = packet[18];
    let (streams, coupled, file_order): (usize, usize, Vec<u8>) = match family {
        0 => {
            if channels > 2 {
                return Err(invalid(format!(
                    "the Opus header says {channels} channels in the layout for one or two"
                )));
            }
            (1, channels - 1, (0..channels as u8).collect())
        }
        1 => {
            if channels > MOST_CHANNELS {
                return Err(invalid(format!(
                    "the Opus header says {channels} channels in the layout for at most 8"
                )));
            }
            let Some(table) = packet.get(19..21 + channels) else {
                return Err(invalid("the Opus header's table of channels is cut off"));
            };
            (
                usize::from(table[0]),
                usize::from(table[1]),
                table[2..].to_vec(),
            )
        }
        other => {
            return Err(Error::Unsupported(format!(
                "the Opus file's channels have no speaker positions (channel mapping family {other})"
            )));
        }
    };
    if streams == 0 {
        return Err(invalid("the Opus header says the packets hold no streams"));
    }
    if coupled > streams {
        return Err(invalid(format!(
            "the Opus header says {coupled} of its {streams} streams are stereo"
        )));
    }
    if let Some(&channel) = file_order
        .iter()
        .find(|&&channel| channel != 255 && usize::from(channel) >= streams + coupled)
    {
        return Err(invalid(format!(
            "the Opus header names channel {channel} of the {} its streams hold",
            streams + coupled
        )));
    }

    let mapping = TO_PLAYER_ORDER[channels - 1]
        .iter()
        .map(|&channel| file_order[channel])
        .collect();
    Ok(Head {
        layout: Layout {
            streams,
            coupled,
            mapping,
        },
        pre_skip,
        gain,
    })
}
