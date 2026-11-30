//! Seeking: the next block starts at exactly the sample asked for.

mod support;

use std::io::{Cursor, Read, Seek};

use softaux_flac::{Reader, parse_frame_header};
use support::Counted;
use support::writer::{Frame, SEEKTABLE, StreamInfoFields, samples, seek_table_block, stream};

const BLOCK: usize = 4096;

/// A mono 8-bit stream and the audio it holds.
struct Audio {
    stream: Vec<u8>,
    samples: Vec<i64>,
}

/// How a test stream is put together.
#[derive(Clone)]
struct Layout {
    /// The size of each block, in order.
    blocks: Vec<usize>,
    /// Marked as having a variable block size, with frames numbered by
    /// their first sample.
    variable: bool,
    /// Frames numbered by their first sample without the mark, as old
    /// encoders did.
    old_variable: bool,
    /// Whether the stream states its length.
    states_length: bool,
    /// Whether it has a seek table, with a point for every tenth frame.
    seek_table: bool,
    /// Added to the byte offset of every seek point, to make the table wrong.
    seek_table_shift: u64,
    /// Bytes put into the middle of every block's audio.
    planted: Vec<u8>,
}

impl Layout {
    /// A stream of `frames` blocks of 4096 samples that states its length.
    fn fixed(frames: usize) -> Self {
        Self {
            blocks: vec![BLOCK; frames],
            variable: false,
            old_variable: false,
            states_length: true,
            seek_table: false,
            seek_table_shift: 0,
            planted: Vec::new(),
        }
    }

    /// Blocks of several sizes, repeated.
    fn varying(frames: usize) -> Vec<usize> {
        [4096, 1000, 2500, 4096, 333]
            .into_iter()
            .cycle()
            .take(frames)
            .collect()
    }

    fn build(&self) -> Audio {
        let total: usize = self.blocks.iter().sum();
        let mut audio = samples(11, total, 8);
        let mut frames = Vec::new();
        let mut first = 0;
        for (index, &size) in self.blocks.iter().enumerate() {
            if !self.planted.is_empty() {
                let at = first + size / 2;
                for (sample, &byte) in audio[at..].iter_mut().zip(&self.planted) {
                    *sample = i64::from(byte as i8);
                }
            }
            let counts_samples = self.variable || self.old_variable;
            frames.push(Frame {
                variable_block_size: self.variable,
                number: if counts_samples {
                    first as u64
                } else {
                    index as u64
                },
                ..Frame::verbatim(0, 8, vec![audio[first..first + size].to_vec()])
            });
            first += size;
        }

        let mut info = StreamInfoFields::new(1, 8);
        info.min_block_size = *self.blocks.iter().min().unwrap() as u16;
        info.max_block_size = *self.blocks.iter().max().unwrap() as u16;
        if self.states_length {
            info.total_samples = total as u64;
        }
        let mut blocks = Vec::new();
        if self.seek_table {
            let mut points = Vec::new();
            let (mut offset, mut sample) = (0u64, 0u64);
            for (index, frame) in frames.iter().enumerate() {
                if index % 10 == 0 {
                    points.push((
                        sample,
                        offset + self.seek_table_shift,
                        frame.block_size() as u16,
                    ));
                }
                offset += frame.to_bytes().len() as u64;
                sample += frame.block_size() as u64;
            }
            blocks.push((SEEKTABLE, seek_table_block(&points)));
        }
        Audio {
            stream: stream(&info, &blocks, &frames),
            samples: audio,
        }
    }
}

/// Everything from the reader's position to the end.
fn rest<R: Read + Seek>(reader: &mut Reader<R>) -> Vec<i64> {
    let mut audio = Vec::new();
    while let Some(block) = reader.next_block().unwrap() {
        audio.extend_from_slice(block.channel(0));
    }
    audio
}

/// The audio decoded after a seek to `sample`.
fn audio_from(audio: &Audio, sample: u64) -> Vec<i64> {
    let mut reader = Reader::open(Cursor::new(audio.stream.clone())).unwrap();
    reader.seek(sample).unwrap();
    rest(&mut reader)
}

/// Whether the audio decoded after a seek to `sample` is the stream's audio
/// from that sample on. Compared here so that a failure does not print two
/// megabytes of samples.
fn lands_on(audio: &Audio, sample: u64) -> bool {
    audio_from(audio, sample) == audio.samples[sample as usize..]
}

// Where a seek lands.

// nornheim: SOFT-43
#[test]
fn seek_to_the_start_of_a_frame_gives_the_audio_from_that_sample_on() {
    let audio = Layout::fixed(200).build();

    assert!(lands_on(&audio, 123 * BLOCK as u64));
}

// nornheim: SOFT-43
#[test]
fn seek_into_a_frame_gives_the_audio_from_that_sample_on() {
    let audio = Layout::fixed(200).build();

    assert!(lands_on(&audio, 123 * BLOCK as u64 + 1777));
}

// nornheim: SOFT-43
#[test]
fn seek_to_the_last_sample_gives_that_one_sample() {
    let audio = Layout::fixed(200).build();
    let last = audio.samples.len() as u64 - 1;

    assert_eq!(audio_from(&audio, last), audio.samples[last as usize..]);
}

// nornheim: SOFT-43
#[test]
fn seek_in_a_stream_of_a_few_frames_gives_the_audio_from_that_sample_on() {
    let audio = Layout::fixed(3).build();

    assert!(lands_on(&audio, 5000));
}

// nornheim: SOFT-43
#[test]
fn seek_returns_the_sample_asked_for() {
    let audio = Layout::fixed(200).build();
    let mut reader = Reader::open(Cursor::new(audio.stream)).unwrap();

    assert_eq!(reader.seek(500_123).unwrap(), 500_123);
}

// nornheim: SOFT-43
#[test]
fn position_after_a_seek_is_the_sample_asked_for() {
    let audio = Layout::fixed(200).build();
    let mut reader = Reader::open(Cursor::new(audio.stream)).unwrap();

    reader.seek(500_123).unwrap();

    assert_eq!(reader.position(), 500_123);
}

// nornheim: SOFT-43
#[test]
fn first_block_after_a_seek_says_it_starts_at_the_sample_asked_for() {
    let audio = Layout::fixed(200).build();
    let mut reader = Reader::open(Cursor::new(audio.stream)).unwrap();
    reader.seek(500_123).unwrap();

    let block = reader.next_block().unwrap().unwrap();

    assert_eq!(block.first_sample(), 500_123);
}

// nornheim: SOFT-43
#[test]
fn seek_back_after_a_seek_forward_gives_the_audio_from_the_earlier_sample_on() {
    let audio = Layout::fixed(200).build();
    let mut reader = Reader::open(Cursor::new(audio.stream.clone())).unwrap();
    reader.seek(700_000).unwrap();

    reader.seek(40_000).unwrap();

    assert!(rest(&mut reader) == audio.samples[40_000..]);
}

// nornheim: SOFT-43
#[test]
fn seek_to_the_start_after_decoding_to_the_end_gives_the_whole_audio_again() {
    let audio = Layout::fixed(200).build();
    let mut reader = Reader::open(Cursor::new(audio.stream.clone())).unwrap();
    rest(&mut reader);

    reader.seek(0).unwrap();

    assert!(rest(&mut reader) == audio.samples);
}

// The end.

// nornheim: SOFT-43
#[test]
fn seek_to_the_length_of_the_stream_returns_the_length() {
    let audio = Layout::fixed(200).build();
    let length = audio.samples.len() as u64;
    let mut reader = Reader::open(Cursor::new(audio.stream)).unwrap();

    assert_eq!(reader.seek(length).unwrap(), length);
}

// nornheim: SOFT-43
#[test]
fn seek_beyond_the_end_returns_the_length() {
    let audio = Layout::fixed(200).build();
    let length = audio.samples.len() as u64;
    let mut reader = Reader::open(Cursor::new(audio.stream)).unwrap();

    assert_eq!(reader.seek(length + 1_000_000).unwrap(), length);
}

// nornheim: SOFT-43
#[test]
fn decoding_after_a_seek_beyond_the_end_gives_the_end_of_the_audio() {
    let audio = Layout::fixed(200).build();

    assert_eq!(audio_from(&audio, u64::MAX), []);
}

// Kinds of stream.

// nornheim: SOFT-43
#[test]
fn seek_in_a_stream_with_a_seek_table_gives_the_audio_from_that_sample_on() {
    let audio = Layout {
        seek_table: true,
        ..Layout::fixed(200)
    }
    .build();

    assert!(lands_on(&audio, 123 * BLOCK as u64 + 1777));
}

// nornheim: SOFT-43
#[test]
fn seek_before_the_first_point_of_a_seek_table_gives_the_audio_from_that_sample_on() {
    let audio = Layout {
        seek_table: true,
        ..Layout::fixed(200)
    }
    .build();

    assert!(lands_on(&audio, 17));
}

// nornheim: SOFT-43
#[test]
fn seek_with_a_seek_table_whose_offsets_are_wrong_gives_the_audio_from_that_sample_on() {
    // Every point lies a good many frames further on than it says.
    let audio = Layout {
        seek_table: true,
        seek_table_shift: 300_000,
        ..Layout::fixed(200)
    }
    .build();

    assert!(lands_on(&audio, 123 * BLOCK as u64 + 1777));
}

// nornheim: SOFT-43
#[test]
fn seek_in_a_stream_of_variable_block_size_gives_the_audio_from_that_sample_on() {
    let audio = Layout {
        blocks: Layout::varying(300),
        variable: true,
        ..Layout::fixed(0)
    }
    .build();

    assert!(lands_on(&audio, 400_321));
}

// nornheim: SOFT-43
#[test]
fn seek_in_a_stream_of_variable_block_size_with_a_seek_table_gives_the_audio_from_that_sample_on() {
    let audio = Layout {
        blocks: Layout::varying(300),
        variable: true,
        seek_table: true,
        ..Layout::fixed(0)
    }
    .build();

    assert!(lands_on(&audio, 400_321));
}

// nornheim: SOFT-43
#[test]
fn seek_in_an_old_stream_that_counts_samples_without_the_mark_gives_the_audio_from_that_sample_on()
{
    let audio = Layout {
        blocks: Layout::varying(300),
        old_variable: true,
        ..Layout::fixed(0)
    }
    .build();

    assert!(lands_on(&audio, 400_321));
}

// nornheim: SOFT-43
#[test]
fn seek_in_a_stream_whose_last_frame_is_short_gives_the_audio_from_that_sample_on() {
    let mut blocks = vec![BLOCK; 200];
    blocks.push(77);
    let audio = Layout {
        blocks,
        ..Layout::fixed(0)
    }
    .build();

    assert!(lands_on(&audio, 200 * BLOCK as u64 + 5));
}

// nornheim: SOFT-43
#[test]
fn seek_in_a_stream_of_unknown_length_gives_the_audio_from_that_sample_on() {
    let audio = Layout {
        states_length: false,
        ..Layout::fixed(200)
    }
    .build();

    assert!(lands_on(&audio, 123 * BLOCK as u64 + 1777));
}

// nornheim: SOFT-43
#[test]
fn seek_beyond_the_end_of_a_stream_of_unknown_length_returns_the_length_it_turns_out_to_have() {
    let audio = Layout {
        states_length: false,
        ..Layout::fixed(200)
    }
    .build();
    let length = audio.samples.len() as u64;
    let mut reader = Reader::open(Cursor::new(audio.stream)).unwrap();

    assert_eq!(reader.seek(length + 5).unwrap(), length);
}

// What is not a frame.

/// The bytes of a frame header that checks out, saying it is frame 3.
fn false_header() -> Vec<u8> {
    let frame = Frame::verbatim(3, 8, vec![vec![0; BLOCK]]).to_bytes();
    let length = parse_frame_header(&frame).unwrap().length;
    frame[..length].to_vec()
}

// nornheim: SOFT-43
#[test]
fn bytes_planted_in_the_audio_are_a_frame_header_that_checks_out() {
    let header = parse_frame_header(&false_header()).unwrap();

    assert_eq!((header.number, header.block_size), (3, BLOCK as u32));
}

// nornheim: SOFT-43
#[test]
fn seek_past_audio_that_looks_like_frame_headers_gives_the_audio_from_that_sample_on() {
    let audio = Layout {
        planted: false_header(),
        ..Layout::fixed(200)
    }
    .build();

    assert!(lands_on(&audio, 123 * BLOCK as u64 + 1777));
}

// nornheim: SOFT-43
#[test]
fn seek_past_audio_that_looks_like_frame_headers_reads_as_little_as_without_them() {
    let plain = Layout::fixed(200).build();
    let planted = Layout {
        planted: false_header(),
        ..Layout::fixed(200)
    }
    .build();
    let bytes_read_seeking = |audio: Audio| {
        let mut reader = Reader::open(Counted::new(audio.stream)).unwrap();
        reader.seek(123 * BLOCK as u64 + 1777).unwrap();
        reader.into_inner().bytes_read
    };

    assert_eq!(bytes_read_seeking(planted), bytes_read_seeking(plain));
}

// How much is read.

// nornheim: SOFT-43
#[test]
fn opening_and_seeking_in_an_hour_of_audio_reads_less_than_two_mebibytes() {
    // An hour of 8-bit mono at 8 kHz, stored as it is: 28.8 MB.
    let frames = 3600 * 8000 / BLOCK;
    let audio = Layout::fixed(frames).build();
    let mut reader = Reader::open(Counted::new(audio.stream)).unwrap();

    reader.seek(17_654_321).unwrap();

    let read = reader.into_inner().bytes_read;
    assert!(read < 2 * 1024 * 1024, "{read} bytes were read");
}
