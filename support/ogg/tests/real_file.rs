//! A file written by another program, ffmpeg, read against what its own
//! ffprobe says is in it. See `files/make.sh`.

mod support;

use softaux_ogg::Event;
use support::events;

const FILE: &[u8] = include_bytes!("files/tone.opus");

/// The sizes of the audio packets, as ffprobe lists them.
const AUDIO_PACKETS: [usize; 76] = [
    95, 66, 59, 56, 59, 62, 72, 66, 69, 44, 48, 51, 50, 46, 53, 52, 48, 79, 80, 78, 78, 78, 78, 78,
    78, 80, 81, 81, 82, 83, 86, 85, 85, 85, 84, 86, 85, 85, 85, 84, 86, 85, 85, 85, 84, 86, 85, 85,
    85, 84, 86, 85, 85, 85, 84, 86, 85, 85, 85, 84, 86, 85, 85, 85, 84, 86, 85, 85, 85, 84, 86, 85,
    85, 85, 84, 117,
];

// nornheim: SOFT-119/AC1
#[test]
fn file_written_by_ffmpeg_gives_only_packets_of_the_sizes_ffprobe_lists() {
    let sizes: Vec<_> = events(FILE)
        .iter()
        .map(|event| match event {
            Event::Packet(packet) => packet.data.len(),
            other => panic!("expected a packet, found {other:?}"),
        })
        .collect();

    // The two header packets come before the audio; ffprobe does not list
    // them. Their sizes are those of the Opus header and of the tags.
    let mut expected = vec![19, 71];
    expected.extend(AUDIO_PACKETS);
    assert_eq!(sizes, expected);
}

// nornheim: SOFT-119/AC1
#[test]
fn file_written_by_ffmpeg_begins_with_the_opus_header_packet() {
    let events = events(FILE);
    let Some(Event::Packet(first)) = events.first() else {
        panic!("expected a packet first, found {:?}", events.first());
    };

    assert_eq!(&first.data[..8], b"OpusHead");
}

// nornheim: SOFT-119/AC1
#[test]
fn file_written_by_ffmpeg_gives_a_position_every_fifth_of_a_second_and_at_its_end() {
    let granules: Vec<_> = events(FILE)
        .iter()
        .filter_map(|event| match event {
            Event::Packet(packet) => packet.granule,
            _ => None,
        })
        .collect();

    // The two header pages, then a page for each 9,600 samples, and the
    // end: a second and a half and the 312 samples the encoder puts first.
    assert_eq!(
        granules,
        [0, 0, 9600, 19200, 28800, 38400, 48000, 57600, 67200, 72312]
    );
}
