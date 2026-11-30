//! Damaged streams: silence where audio is lost, the audio after it at its
//! own position, and an end to it when nothing more can be read.

mod support;

use std::io::Cursor;

use softaux_flac::{Damage, Error, Reader};
use support::Counted;
use support::writer::{Frame, StreamInfoFields, samples, stream};

const BLOCK: usize = 256;
const FRAMES: usize = 40;

/// A mono 8-bit stream of forty frames of 256 samples that states its
/// length, its frames, and the audio it holds.
struct Audio {
    info: StreamInfoFields,
    frames: Vec<Frame>,
    samples: Vec<i64>,
}

impl Audio {
    fn new() -> Self {
        Self::with(false)
    }

    /// With frames numbered by their first sample instead of counted.
    fn with(variable: bool) -> Self {
        let samples = samples(5, BLOCK * FRAMES, 8);
        let frames = (0..FRAMES)
            .map(|index| Frame {
                variable_block_size: variable,
                number: if variable { index * BLOCK } else { index } as u64,
                ..Frame::verbatim(0, 8, vec![samples[index * BLOCK..][..BLOCK].to_vec()])
            })
            .collect();
        let mut info = StreamInfoFields::new(1, 8);
        info.min_block_size = BLOCK as u16;
        info.max_block_size = BLOCK as u16;
        info.total_samples = (BLOCK * FRAMES) as u64;
        Self {
            info,
            frames,
            samples,
        }
    }

    fn stream(&self) -> Vec<u8> {
        stream(&self.info, &[], &self.frames)
    }

    /// Where a frame starts in the stream.
    fn offset_of(&self, frame: usize) -> usize {
        // The marker and the stream information with its header.
        42 + self.frames[..frame]
            .iter()
            .map(|frame| frame.to_bytes().len())
            .sum::<usize>()
    }

    /// The stream with one byte of the audio of each of these frames
    /// changed, so that their checksums fail.
    fn with_frames_broken(&self, frames: &[usize]) -> Vec<u8> {
        let mut stream = self.stream();
        for &frame in frames {
            stream[self.offset_of(frame) + 100] ^= 0x55;
        }
        stream
    }

    /// The audio with silence in place of these frames.
    fn with_silence_for(&self, frames: &[usize]) -> Vec<i64> {
        let mut samples = self.samples.clone();
        for &frame in frames {
            samples[frame * BLOCK..][..BLOCK].fill(0);
        }
        samples
    }
}

/// What decoding a stream to its end gives: the audio, then how it ended.
struct Decoded {
    samples: Vec<i64>,
    error: Option<String>,
    damage: Vec<Damage>,
    /// What the call after the error gave: the number of samples, or none
    /// at the end of the audio.
    after_error: Option<usize>,
}

fn decode(stream: Vec<u8>) -> Decoded {
    let mut reader = Reader::open(Cursor::new(stream)).unwrap();
    let mut samples = Vec::new();
    let mut error = None;
    let mut after_error = None;
    loop {
        match reader.next_block() {
            Ok(Some(block)) => samples.extend_from_slice(block.channel(0)),
            Ok(None) => break,
            Err(Error::Invalid(reason)) => {
                error = Some(reason);
                after_error = reader.next_block().unwrap().map(|block| block.len());
                break;
            }
            Err(other) => panic!("{other}"),
        }
    }
    Decoded {
        samples,
        error,
        damage: reader.take_damage(),
        after_error,
    }
}

// A frame that is lost.

// nornheim: SOFT-44
#[test]
fn frame_whose_checksum_fails_is_given_as_silence_with_the_audio_around_it_in_place() {
    let audio = Audio::new();

    let decoded = decode(audio.with_frames_broken(&[7]));

    assert!(decoded.samples == audio.with_silence_for(&[7]));
}

// nornheim: SOFT-44
#[test]
fn several_frames_lost_in_a_row_are_given_as_silence_of_their_length_together() {
    let audio = Audio::new();

    let decoded = decode(audio.with_frames_broken(&[7, 8, 9]));

    assert!(decoded.samples == audio.with_silence_for(&[7, 8, 9]));
}

// nornheim: SOFT-44
#[test]
fn frames_lost_in_two_places_are_each_given_as_silence() {
    let audio = Audio::new();

    let decoded = decode(audio.with_frames_broken(&[3, 30]));

    assert!(decoded.samples == audio.with_silence_for(&[3, 30]));
}

// nornheim: SOFT-44
#[test]
fn first_frame_lost_is_given_as_silence_before_the_audio_of_the_second() {
    let audio = Audio::new();

    let decoded = decode(audio.with_frames_broken(&[0]));

    assert!(decoded.samples == audio.with_silence_for(&[0]));
}

// nornheim: SOFT-44
#[test]
fn frame_lost_in_a_stream_that_numbers_samples_is_given_as_silence_of_its_length() {
    let audio = Audio::with(true);

    let decoded = decode(audio.with_frames_broken(&[7]));

    assert!(decoded.samples == audio.with_silence_for(&[7]));
}

// nornheim: SOFT-44
#[test]
fn frame_whose_header_disagrees_with_the_stream_on_bit_depth_is_given_as_silence() {
    let mut audio = Audio::new();
    audio.frames[7] = Frame {
        state_bit_depth: true,
        ..Frame::verbatim(7, 16, vec![samples(1, BLOCK, 16)])
    };

    let decoded = decode(audio.stream());

    assert!(decoded.samples == audio.with_silence_for(&[7]));
}

// nornheim: SOFT-44
#[test]
fn frame_whose_header_disagrees_with_the_stream_on_sample_rate_is_given_as_silence() {
    let mut audio = Audio::new();
    audio.frames[7].sample_rate = Some(48_000);

    let decoded = decode(audio.stream());

    assert!(decoded.samples == audio.with_silence_for(&[7]));
}

// nornheim: SOFT-44
#[test]
fn frames_taken_out_of_the_file_are_given_as_silence_of_their_length() {
    let audio = Audio::new();
    let mut stream = audio.stream();
    stream.drain(audio.offset_of(7)..audio.offset_of(10));

    let decoded = decode(stream);

    assert!(decoded.samples == audio.with_silence_for(&[7, 8, 9]));
}

// nornheim: SOFT-44
#[test]
fn bytes_that_are_no_frame_between_two_frames_leave_the_audio_whole() {
    let audio = Audio::new();
    let mut stream = audio.stream();
    let at = audio.offset_of(7);
    stream.splice(at..at, [0xde, 0xad, 0xff, 0xf8, 0x00, 0xbe, 0xef]);

    let decoded = decode(stream);

    assert!(decoded.samples == audio.samples);
}

// nornheim: SOFT-44
#[test]
fn frame_repeated_in_the_file_is_played_once() {
    let mut audio = Audio::new();
    let repeated = audio.frames[7].clone();
    audio.frames.insert(8, repeated);

    let decoded = decode(audio.stream());

    assert!(decoded.samples == audio.samples);
}

// nornheim: SOFT-44
#[test]
fn lost_frame_is_reported_with_its_place_its_length_and_what_was_wrong() {
    let audio = Audio::new();

    let decoded = decode(audio.with_frames_broken(&[7]));

    assert_eq!(
        decoded.damage,
        [Damage {
            sample: 7 * BLOCK as u64,
            samples: BLOCK as u64,
            reason: "the frame checksum does not match".into(),
        }]
    );
}

// nornheim: SOFT-44
#[test]
fn frames_missing_from_the_file_are_reported_as_missing() {
    let audio = Audio::new();
    let mut stream = audio.stream();
    stream.drain(audio.offset_of(7)..audio.offset_of(10));

    let decoded = decode(stream);

    assert_eq!(
        decoded.damage,
        [Damage {
            sample: 7 * BLOCK as u64,
            samples: 3 * BLOCK as u64,
            reason: "frames are missing from the file".into(),
        }]
    );
}

// nornheim: SOFT-44
#[test]
fn stream_decoded_whole_reports_no_damage() {
    let decoded = decode(Audio::new().stream());

    assert_eq!(decoded.damage, []);
}

// Seeking where frames are lost.

// nornheim: SOFT-44
#[test]
fn seek_into_a_lost_frame_gives_silence_to_its_end_and_the_audio_after_it() {
    let audio = Audio::new();
    let mut reader = Reader::open(Cursor::new(audio.with_frames_broken(&[7]))).unwrap();
    let target = 7 * BLOCK + 100;

    reader.seek(target as u64).unwrap();

    let mut rest = Vec::new();
    while let Some(block) = reader.next_block().unwrap() {
        rest.extend_from_slice(block.channel(0));
    }
    assert!(rest == audio.with_silence_for(&[7])[target..]);
}

// Nothing more to read.

/// The stream cut in the middle of frame 30.
fn cut_inside_frame_30(audio: &Audio) -> Vec<u8> {
    let mut stream = audio.stream();
    stream.truncate(audio.offset_of(30) + 50);
    stream
}

// nornheim: SOFT-44
#[test]
fn stream_cut_inside_a_frame_gives_the_audio_of_every_whole_frame_before_the_cut() {
    let audio = Audio::new();

    let decoded = decode(cut_inside_frame_30(&audio));

    assert!(decoded.samples == audio.samples[..30 * BLOCK]);
}

// nornheim: SOFT-44
#[test]
fn stream_cut_inside_a_frame_fails_after_its_last_whole_frame_naming_the_sample() {
    let audio = Audio::new();

    let decoded = decode(cut_inside_frame_30(&audio));

    assert_eq!(
        decoded.error.as_deref(),
        Some("no frame can be read after sample 7680: the file ends inside a frame")
    );
}

// nornheim: SOFT-44
#[test]
fn decoding_on_after_the_failure_gives_the_end_of_the_audio() {
    let audio = Audio::new();

    let decoded = decode(cut_inside_frame_30(&audio));

    assert_eq!(decoded.after_error, None);
}

// nornheim: SOFT-44
#[test]
fn stream_cut_between_two_frames_fails_naming_how_far_it_got_of_its_stated_length() {
    let audio = Audio::new();
    let mut stream = audio.stream();
    stream.truncate(audio.offset_of(30));

    let decoded = decode(stream);

    assert_eq!(
        decoded.error.as_deref(),
        Some("the file ends at sample 7680 of 10240")
    );
}

// nornheim: SOFT-44
#[test]
fn stream_with_no_frame_after_its_metadata_fails_at_the_first_decode() {
    let audio = Audio::new();
    let mut stream = audio.stream();
    stream.truncate(42);
    stream.extend(std::iter::repeat_n(0x5a, 5000));

    let decoded = decode(stream);

    assert_eq!(
        (decoded.samples.len(), decoded.error.as_deref()),
        (
            0,
            Some("no frame can be read after sample 0: no frame starts here")
        )
    );
}

// nornheim: SOFT-44
#[test]
fn last_frames_lost_are_not_made_up_from_the_stated_length() {
    let audio = Audio::new();

    let decoded = decode(audio.with_frames_broken(&[38, 39]));

    assert!(decoded.samples == audio.samples[..38 * BLOCK]);
}

// Bounded work on streams changed at random.

/// The stream with bytes after the metadata changed at places and to values
/// that follow from `seed`.
fn corrupted(audio: &Audio, seed: u64) -> Vec<u8> {
    let mut stream = audio.stream();
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    for _ in 0..25 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let at = 42 + (state >> 33) as usize % (stream.len() - 42);
        stream[at] = (state >> 24) as u8;
    }
    stream
}

const SEEDS: std::ops::Range<u64> = 0..200;

// nornheim: SOFT-44
#[test]
fn streams_changed_at_random_never_hold_more_in_memory_than_the_stream_information_allows() {
    let audio = Audio::new();
    let over: Vec<(u64, usize, usize)> = SEEDS
        .filter_map(|seed| {
            let mut reader = Reader::open(Cursor::new(corrupted(&audio, seed))).unwrap();
            while let Ok(Some(_)) = reader.next_block() {}
            (reader.peak_buffered() > reader.buffer_limit())
                .then(|| (seed, reader.peak_buffered(), reader.buffer_limit()))
        })
        .collect();

    assert_eq!(over, []);
}

// nornheim: SOFT-44
#[test]
fn streams_changed_at_random_are_read_through_once_at_most() {
    let audio = Audio::new();
    let size = audio.stream().len() as u64;
    let over: Vec<(u64, u64)> = SEEDS
        .filter_map(|seed| {
            let mut reader = Reader::open(Counted::new(corrupted(&audio, seed))).unwrap();
            while let Ok(Some(_)) = reader.next_block() {}
            let read = reader.into_inner().bytes_read;
            (read > size).then_some((seed, read))
        })
        .collect();

    assert_eq!(over, []);
}

// nornheim: SOFT-44
#[test]
fn streams_changed_at_random_give_no_more_samples_than_the_stream_states() {
    let audio = Audio::new();
    let over: Vec<(u64, usize)> = SEEDS
        .filter_map(|seed| {
            let length = decode(corrupted(&audio, seed)).samples.len();
            (length > audio.samples.len()).then_some((seed, length))
        })
        .collect();

    assert_eq!(over, []);
}

// nornheim: SOFT-44
#[test]
fn streams_changed_at_random_keep_every_sample_they_give_at_its_own_position() {
    // Whatever is given is the stream's audio or silence, sample for sample.
    let audio = Audio::new();
    let misplaced: Vec<u64> = SEEDS
        .filter(|&seed| {
            let decoded = decode(corrupted(&audio, seed));
            decoded
                .samples
                .iter()
                .zip(&audio.samples)
                .any(|(given, original)| *given != 0 && given != original)
        })
        .collect();

    assert_eq!(misplaced, [0u64; 0]);
}
