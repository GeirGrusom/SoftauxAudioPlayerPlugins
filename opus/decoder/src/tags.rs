//! The second packet of an Opus stream, `OpusTags` (RFC 7845, section
//! 5.2): Vorbis comments, with pictures and Opus's loudness among them.

use softaux_vorbis_comment::{Picture, Tag, parse_comments, parse_picture, standard_key};

/// What the packet begins with.
pub(crate) const MAGIC: &[u8; 8] = b"OpusTags";

/// How much louder ReplayGain's level is than that of Opus's own loudness
/// tags, in decibels: -18 LUFS against -23.
const TO_REPLAY_GAIN: f32 = 5.0;

/// What the tags packet holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Tags {
    pub tags: Vec<Tag>,
    pub pictures: Vec<Picture>,
}

/// A gain of Opus's own, a whole number of steps of 1/256 dB that fits in
/// 16 bits, as decibels.
fn r128(value: &str) -> Option<f32> {
    let steps: i16 = value.trim().parse().ok()?;
    Some(f32::from(steps) / 256.0)
}

/// Reads the packet. Opus's loudness tags are given as ReplayGain, which
/// the player knows: the same gain, five decibels up. They count from the
/// audio with the header's gain applied, which is how it is given out.
/// Where a file has both, Opus's own is the one given.
pub(crate) fn read(packet: &[u8]) -> Tags {
    let comments = parse_comments(packet.get(MAGIC.len()..).unwrap_or_default());
    let own = |name: &str| {
        comments
            .iter()
            .find(|(field, _)| field.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| r128(value))
    };
    let (track, album) = (own("R128_TRACK_GAIN"), own("R128_ALBUM_GAIN"));
    let as_replay_gain = |key: &str, gain: f32| Tag {
        key: key.to_owned(),
        value: format!("{:.2} dB", gain + TO_REPLAY_GAIN),
    };

    let mut tags = Tags::default();
    // Each of Opus's own is given once, where the file first has it.
    let (mut track_given, mut album_given) = (false, false);
    for (field, value) in &comments {
        match field.to_ascii_lowercase().as_str() {
            "metadata_block_picture" => {
                tags.pictures
                    .extend(base64(value).as_deref().and_then(parse_picture));
            }
            "r128_track_gain" => {
                if let Some(gain) = track.filter(|_| !track_given) {
                    tags.tags
                        .push(as_replay_gain("replaygain-track-gain", gain));
                    track_given = true;
                }
            }
            "r128_album_gain" => {
                if let Some(gain) = album.filter(|_| !album_given) {
                    tags.tags
                        .push(as_replay_gain("replaygain-album-gain", gain));
                    album_given = true;
                }
            }
            "replaygain_track_gain" if track.is_some() => {}
            "replaygain_album_gain" if album.is_some() => {}
            _ => tags.tags.push(Tag {
                key: standard_key(field),
                value: value.clone(),
            }),
        }
    }
    tags
}

/// The bytes that text in base64 stands for. Padding at the end may be
/// there or not, and line breaks and spaces are passed over. None for
/// text that is not base64.
fn base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0);
    for character in text.bytes() {
        let value = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            bytes.push((bits >> held) as u8);
        }
    }
    Some(bytes)
}
