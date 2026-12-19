//! The committed Opus files, and files put together from their packets.

use std::io::Cursor;

use softaux_ogg::{Event, Packets};
use softaux_ogg_testing::{PageSpec, Piece};
use softaux_opus::{Info, OpusFile, packet_frames};

/// A file of `tests/files`.
pub fn file(name: &str) -> Vec<u8> {
    let path = super::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/files")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The packets of an Opus file.
#[derive(Clone)]
pub struct Parts {
    pub head: Vec<u8>,
    pub tags: Vec<u8>,
    pub audio: Vec<Vec<u8>>,
}

pub fn parts(file: &[u8]) -> Parts {
    let mut reader = Packets::new(file);
    let mut packets = Vec::new();
    while let Some(event) = reader.next_event().expect("the file is read") {
        match event {
            Event::Packet(packet) => packets.push(packet.data),
            other => panic!("expected only packets, found {other:?}"),
        }
    }
    let mut packets = packets.into_iter();
    Parts {
        head: packets.next().expect("the file has a header"),
        tags: packets.next().expect("the file has tags"),
        audio: packets.collect(),
    }
}

/// How many frames the packets hold. One that does not say, which a test
/// has put in the place of a real one, counts as the 960 the files' own
/// packets hold.
pub fn frames_in(packets: &[Vec<u8>]) -> u64 {
    packets
        .iter()
        .map(|packet| packet_frames(packet).unwrap_or(960) as u64)
        .sum()
}

const SERIAL: u32 = 0x0b05_0001;

/// An Opus file of these packets as its pages, one after another: the two
/// headers in a page each, then the audio with `in_a_page` packets to a
/// page. `end` is the place in time the last page states: that of the end
/// of the audio, which may be before the end of its last packet.
pub fn pages(parts: &Parts, in_a_page: usize, end: u64) -> Vec<Vec<u8>> {
    let mut pages = vec![
        PageSpec::new(SERIAL, 0, &[Piece::End(&parts.head)])
            .first()
            .bytes(),
        PageSpec::new(SERIAL, 1, &[Piece::End(&parts.tags)]).bytes(),
    ];
    let mut granule = 0;
    let groups: Vec<_> = parts.audio.chunks(in_a_page).collect();
    for (index, group) in groups.iter().enumerate() {
        granule += frames_in(group);
        let pieces: Vec<_> = group.iter().map(|packet| Piece::End(packet)).collect();
        let page = PageSpec::new(SERIAL, 2 + index as u32, &pieces);
        pages.push(if index + 1 == groups.len() {
            page.granule(end).last().bytes()
        } else {
            page.granule(granule).bytes()
        });
    }
    pages
}

/// Page `index` of the audio as [`pages`] lays it out, counting time from
/// `from` and not from nought, and never the stream's last.
pub fn page_at(parts: &Parts, in_a_page: usize, index: usize, from: u64) -> Vec<u8> {
    let groups: Vec<_> = parts.audio.chunks(in_a_page).collect();
    let granule =
        from + frames_in(&parts.audio[..((index + 1) * in_a_page).min(parts.audio.len())]);
    let pieces: Vec<_> = groups[index]
        .iter()
        .map(|packet| Piece::End(packet))
        .collect();
    PageSpec::new(SERIAL, 2 + index as u32, &pieces)
        .granule(granule)
        .bytes()
}

/// The header packet with other bytes from `at` on.
pub fn head_with(head: &[u8], at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut head = head.to_vec();
    head.splice(
        at..(at + bytes.len()).min(head.len()),
        bytes.iter().copied(),
    );
    head
}

pub fn open(file: &[u8]) -> OpusFile<Cursor<&[u8]>> {
    OpusFile::open(Cursor::new(file), false).expect("the file opens")
}

/// What the file says of itself, and all its audio.
pub fn decode(file: &[u8]) -> (Info, Vec<f32>) {
    let mut opus = open(file);
    let info = opus.info();
    let mut audio = Vec::new();
    // Not a whole number of packets, so that packets are given in parts.
    let mut block = vec![0.0; 1000 * info.channels as usize];
    loop {
        let read = opus.read(&mut block).expect("the audio is decoded");
        if read == 0 {
            break;
        }
        audio.extend_from_slice(&block[..read]);
    }
    (info, audio)
}

/// One channel of audio that has its channels in turn.
pub fn channel(audio: &[f32], channels: usize, channel: usize) -> Vec<f32> {
    audio
        .iter()
        .skip(channel)
        .step_by(channels)
        .copied()
        .collect()
}

/// The signal the files were made from: a sine at half of full scale,
/// at frame `frame` of the recording.
pub fn tone(hz: f64, frame: usize) -> f32 {
    (0.5 * (std::f64::consts::TAU * hz * frame as f64 / 48_000.0).sin()) as f32
}

/// The furthest `audio` is from the tone, where `audio` begins at frame
/// `first` of the recording.
pub fn furthest_from_tone(audio: &[f32], hz: f64, first: usize) -> f32 {
    audio
        .iter()
        .enumerate()
        .map(|(index, sample)| (sample - tone(hz, first + index)).abs())
        .fold(0.0, f32::max)
}

/// Which of the tones is the strongest in the audio.
pub fn strongest_tone(audio: &[f32], tones: &[f64]) -> f64 {
    let strength = |hz: f64| {
        let (mut sine, mut cosine) = (0.0, 0.0);
        for (index, &sample) in audio.iter().enumerate() {
            let angle = std::f64::consts::TAU * hz * index as f64 / 48_000.0;
            sine += f64::from(sample) * angle.sin();
            cosine += f64::from(sample) * angle.cos();
        }
        sine.hypot(cosine)
    };
    tones
        .iter()
        .copied()
        .max_by(|&a, &b| strength(a).total_cmp(&strength(b)))
        .expect("there are tones to choose from")
}

/// A packet of tags with these comments, each written `FIELD=value`.
pub fn tags_packet(comments: &[&str]) -> Vec<u8> {
    let mut packet = b"OpusTags".to_vec();
    let vendor = b"the tests";
    packet.extend((vendor.len() as u32).to_le_bytes());
    packet.extend(vendor);
    packet.extend((comments.len() as u32).to_le_bytes());
    for comment in comments {
        packet.extend((comment.len() as u32).to_le_bytes());
        packet.extend(comment.as_bytes());
    }
    packet
}

/// A FLAC picture block, which is what a picture in the tags is.
pub fn picture_block(
    picture_type: u32,
    media_type: &str,
    description: &str,
    data: &[u8],
) -> Vec<u8> {
    let mut block = picture_type.to_be_bytes().to_vec();
    block.extend((media_type.len() as u32).to_be_bytes());
    block.extend(media_type.as_bytes());
    block.extend((description.len() as u32).to_be_bytes());
    block.extend(description.as_bytes());
    // Width, height, colour depth and number of colours: not stated.
    block.extend([0; 16]);
    block.extend((data.len() as u32).to_be_bytes());
    block.extend(data);
    block
}

/// Bytes as base64, with padding.
pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in bytes.chunks(3) {
        let bits = group
            .iter()
            .fold(0u32, |bits, &byte| bits << 8 | u32::from(byte))
            << (8 * (3 - group.len()));
        for letter in 0..4 {
            text.push(if letter <= group.len() {
                char::from(LETTERS[(bits >> (18 - 6 * letter) & 63) as usize])
            } else {
                '='
            });
        }
    }
    text
}

/// `mono.opus` with other tags.
pub fn with_tags(comments: &[&str]) -> Vec<u8> {
    let mut parts = parts(&file("mono.opus"));
    parts.tags = tags_packet(comments);
    pages(&parts, 10, frames_in(&parts.audio)).concat()
}
