//! Files whose lengths are wrong or were never written: they play to
//! their real end.

mod support;

use softaux_wav_testing::{File, whole};

use support::*;

/// 100 frames of 16-bit stereo, each sample its own number.
fn hundred() -> File {
    let values: Vec<i32> = (0..200).collect();
    File::pcm(2, 44_100, 16, whole(&values, 2))
}

// nornheim: SOFT-135/AC1
#[test]
fn audio_length_of_zero_gives_the_length_the_files_size_gives() {
    let mut file = hundred();
    file.stated_data = Some(0);

    assert_eq!(open(&file.bytes()).info().frames, 100);
}

// nornheim: SOFT-135/AC1
#[test]
fn audio_length_of_all_ones_gives_the_length_the_files_size_gives() {
    let mut file = hundred();
    file.stated_data = Some(0xFFFF_FFFF);

    assert_eq!(open(&file.bytes()).info().frames, 100);
}

// nornheim: SOFT-135/AC1
#[test]
fn file_with_no_audio_length_plays_every_frame_to_its_end() {
    let mut file = hundred();
    file.stated_data = Some(0xFFFF_FFFF);

    let expected: Vec<f32> = (0..200).map(|value| value as f32 / 32_768.0).collect();
    assert_eq!(played(&file.bytes()), expected);
}

// nornheim: SOFT-135/AC2
#[test]
fn file_cut_short_reports_the_whole_frames_it_holds() {
    let mut file = hundred().bytes();
    file.truncate(file.len() - 4 * 30);

    assert_eq!(open(&file).info().frames, 70);
}

// nornheim: SOFT-135/AC2
#[test]
fn file_cut_short_plays_the_whole_frames_it_holds() {
    let mut file = hundred().bytes();
    file.truncate(file.len() - 4 * 30);

    let expected: Vec<f32> = (0..140).map(|value| value as f32 / 32_768.0).collect();
    assert_eq!(played(&file), expected);
}

// nornheim: SOFT-135/AC3
#[test]
fn part_of_a_frame_at_the_end_of_a_file_cut_short_is_left_out() {
    let mut file = hundred().bytes();
    file.truncate(file.len() - 4 * 30 - 3);

    assert_eq!(played(&file).len(), 69 * 2);
}

// nornheim: SOFT-135/AC3
#[test]
fn part_of_a_frame_at_the_end_of_the_audio_chunk_is_left_out() {
    let mut data = whole(&[10, 20, 30, 40], 2);
    data.extend([1, 2, 3]);
    let file = File::pcm(2, 44_100, 16, data).bytes();

    assert_eq!(
        played(&file),
        [10.0, 20.0, 30.0, 40.0].map(|value| value / 32_768.0)
    );
}

// nornheim: SOFT-135/AC4
#[test]
fn file_whose_riff_length_is_too_short_plays_its_whole_audio_chunk() {
    let mut file = hundred();
    file.stated_riff = Some(40);

    assert_eq!(played(&file.bytes()).len(), 200);
}

// nornheim: SOFT-135/AC4
#[test]
fn file_whose_riff_length_was_never_written_plays_its_whole_audio_chunk() {
    let mut file = hundred();
    file.stated_riff = Some(0);

    assert_eq!(played(&file.bytes()).len(), 200);
}

// nornheim: SOFT-135/AC2
#[test]
fn source_that_ends_before_the_length_it_had_gives_what_it_holds_and_then_the_end() {
    // A source that says it is as long as the file was, and gives less: a
    // file cut short while it is open.
    use std::io::{Read, Seek, SeekFrom};
    struct Shrinks {
        bytes: Vec<u8>,
        at: usize,
        ends: usize,
    }
    impl Read for Shrinks {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = buffer.len().min(self.ends.saturating_sub(self.at));
            buffer[..count].copy_from_slice(&self.bytes[self.at..self.at + count]);
            self.at += count;
            Ok(count)
        }
    }
    impl Seek for Shrinks {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.at = match to {
                SeekFrom::Start(at) => at as usize,
                SeekFrom::End(_) => self.bytes.len(),
                SeekFrom::Current(_) => self.at,
            };
            Ok(self.at as u64)
        }
    }
    let written = hundred();
    let bytes = written.bytes();
    let mut source = Shrinks {
        ends: bytes.len(),
        bytes,
        at: 0,
    };
    // 25 frames are left of the 100.
    source.ends = written.data_at() + 100;
    let mut file = softaux_wav::Wav::open(source, false).unwrap();

    assert_eq!(rest(&mut file).len(), 50);
}
