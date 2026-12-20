//! The tags of a `LIST` chunk of the kind `INFO`: entries of a name of four
//! letters and a text, as the player's standard tag keys.

use crate::Tag;
use crate::riff::{CHUNK_HEADER, chunk};

/// What the bytes 0x80 to 0x9F are in Windows-1252. The five it leaves
/// without a meaning are given as the control characters of the same
/// number, as browsers do.
const WINDOWS_1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

/// A text as UTF-8 where it is that, and as Windows-1252 where it is not:
/// the format names no encoding, and those two are what programs write.
fn text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes
            .iter()
            .map(|byte| match byte {
                0x80..=0x9F => WINDOWS_1252_HIGH[usize::from(byte - 0x80)],
                byte => char::from(*byte),
            })
            .collect(),
    }
}

/// The standard key for an entry's name, or the name in lowercase.
fn standard_key(name: &[u8; 4]) -> String {
    let key = match name {
        b"INAM" => "title",
        b"IART" => "artist",
        b"IPRD" => "album",
        b"ICRD" => "date",
        // `ITRK` is what most programs write, and `IPRT` what ffmpeg does.
        b"ITRK" | b"IPRT" => "track-number",
        b"IGNR" => "genre",
        b"ICMT" => "comment",
        _ => return String::from_utf8_lossy(name).trim().to_ascii_lowercase(),
    };
    key.to_owned()
}

/// The tags among `entries`, which is what the chunk holds after `INFO`.
/// Where the chunk is cut short, the entries before that are given.
pub fn tags(mut entries: &[u8]) -> Vec<Tag> {
    let mut tags = Vec::new();
    while entries.len() >= CHUNK_HEADER {
        let (name, length) = chunk(entries);
        let rest = &entries[CHUNK_HEADER..];
        let Ok(length) = usize::try_from(length) else {
            break;
        };
        if length > rest.len() {
            break;
        }
        // The text ends at its first zero; programs fill out with more.
        let written = &rest[..length];
        let written = written
            .iter()
            .position(|byte| *byte == 0)
            .map_or(written, |end| &written[..end]);
        let value = text(written).trim().to_owned();
        if !value.is_empty() {
            tags.push(Tag {
                key: standard_key(&name),
                value,
            });
        }
        entries = &rest[(length + length % 2).min(rest.len())..];
    }
    tags
}
