//! Seeking where the frames cannot all be counted cheaply, and playing
//! through what is missing: files made here from the committed ones.

mod support;

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use softaux_mp3::Mp3;
use support::{committed, most_apart};

/// A second of tones at a constant bit rate, without an information frame:
/// 40 MP3 frames of 1152 samples.
const BARE: &str = "tones-44100-stereo-cbr-bare.mp3";
const FRAME: usize = 1152;

fn bare() -> Vec<u8> {
    std::fs::read(committed(BARE)).unwrap()
}

/// Where each MP3 frame of the bare file begins, and the file's end. Its
/// frames are 417 bytes, or 418 when the header's padding bit says so.
fn frame_starts(file: &[u8]) -> Vec<usize> {
    let mut starts = vec![0];
    while *starts.last().unwrap() < file.len() {
        let at = *starts.last().unwrap();
        starts.push(at + 417 + usize::from(file[at + 2] >> 1 & 1));
    }
    starts
}

/// Twenty seconds: the bare file twenty times over. About 330 KiB.
fn long() -> Vec<u8> {
    bare().repeat(20)
}

fn open(file: Vec<u8>) -> Mp3<Cursor<Vec<u8>>> {
    Mp3::open(Cursor::new(file), false).unwrap()
}

/// Up to `samples` samples from where the file is.
fn next(file: &mut Mp3<Cursor<Vec<u8>>>, samples: usize) -> Vec<f32> {
    let mut audio = vec![0.0; samples * 2];
    let mut values = 0;
    while values < audio.len() {
        let read = file.read(&mut audio[values..]).unwrap();
        if read == 0 {
            break;
        }
        values += read;
    }
    audio.truncate(values);
    audio
}

fn whole(file: Vec<u8>) -> Vec<f32> {
    let mut file = open(file);
    let mut audio = Vec::new();
    loop {
        let piece = next(&mut file, 4096);
        if piece.is_empty() {
            return audio;
        }
        audio.extend(piece);
    }
}

/// How many samples after `sample` in `whole` the audio `after` is from:
/// the shift at which the two are the same. The tones do not repeat
/// exactly within the shifts looked at, so there is one such shift.
fn samples_late(whole: &[f32], sample: usize, after: &[f32]) -> Option<i64> {
    (-3 * FRAME as i64..=3 * FRAME as i64).find(|&late| {
        let from = (sample as i64 + late) as usize * 2;
        whole
            .get(from..from + after.len())
            .is_some_and(|there| most_apart(there, after) < 1e-6)
    })
}

/// A source that counts the bytes read from it.
struct Counted {
    inner: Cursor<Vec<u8>>,
    bytes_read: Arc<AtomicU64>,
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.bytes_read.fetch_add(count as u64, Relaxed);
        Ok(count)
    }
}

impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

// nornheim: SOFT-100
#[test]
fn seek_within_the_longest_walk_leaves_the_position_counted() {
    let mut file = open(long());
    file.seek(500_000).unwrap();
    assert!(!file.position_is_worked_out());
}

// nornheim: SOFT-100
#[test]
fn seek_further_than_the_longest_walk_works_the_position_out() {
    let mut file = open(long());
    file.set_longest_walk(64 * 1024);
    file.seek(500_000).unwrap();
    assert!(file.position_is_worked_out());
}

// nornheim: SOFT-100
#[test]
fn seek_to_a_worked_out_place_returns_the_sample_asked_for() {
    let mut file = open(long());
    file.set_longest_walk(64 * 1024);
    assert_eq!(file.seek(500_000).unwrap(), 500_000);
}

// nornheim: SOFT-100
#[test]
fn audio_after_a_worked_out_seek_at_a_constant_bit_rate_is_within_a_frame_of_the_sample() {
    let straight = whole(long());
    let mut file = open(long());
    file.set_longest_walk(64 * 1024);
    file.seek(500_000).unwrap();
    let late = samples_late(&straight, 500_000, &next(&mut file, 4096)).unwrap();
    assert!(late.abs() <= FRAME as i64, "{late} samples late");
}

// nornheim: SOFT-100
#[test]
fn seek_onward_from_a_worked_out_place_moves_by_the_samples_between() {
    let straight = whole(long());
    let mut file = open(long());
    file.set_longest_walk(64 * 1024);
    file.seek(500_000).unwrap();
    let first = samples_late(&straight, 500_000, &next(&mut file, 4096)).unwrap();
    file.seek(530_000).unwrap();
    let second = samples_late(&straight, 530_000, &next(&mut file, 4096)).unwrap();
    assert_eq!(second, first);
}

// nornheim: SOFT-100
#[test]
fn seek_back_to_what_was_played_after_a_worked_out_seek_is_exact() {
    let straight = whole(long());
    let mut file = open(long());
    file.set_longest_walk(64 * 1024);
    next(&mut file, 30_000);
    file.seek(500_000).unwrap();
    file.seek(12_345).unwrap();
    assert_eq!(next(&mut file, 4096), straight[12_345 * 2..][..4096 * 2]);
}

// nornheim: SOFT-100
#[test]
fn seek_back_to_what_was_played_leaves_the_position_counted() {
    let mut file = open(long());
    file.set_longest_walk(64 * 1024);
    next(&mut file, 30_000);
    file.seek(500_000).unwrap();
    file.seek(12_345).unwrap();
    assert!(!file.position_is_worked_out());
}

// nornheim: SOFT-100
#[test]
fn seek_far_into_a_long_file_reads_a_small_part_of_it() {
    // Twenty minutes, 19 MiB: further to its middle than a seek walks.
    let file = bare().repeat(1200);
    let bytes_read = Arc::new(AtomicU64::new(0));
    let source = Counted {
        inner: Cursor::new(file),
        bytes_read: bytes_read.clone(),
    };
    let mut file = Mp3::open(source, false).unwrap();
    let opened = bytes_read.load(Relaxed);
    file.seek(600 * 44_100).unwrap();
    file.read(&mut [0.0; 2048]).unwrap();
    // A piece to find where the audio begins, and a piece at the target.
    assert_eq!(bytes_read.load(Relaxed) - opened, 2 * 64 * 1024);
}

// nornheim: SOFT-100
#[test]
fn seek_beyond_the_end_of_a_file_that_states_no_length_returns_the_length_counted() {
    // A variable bit rate file without its information frame, which is
    // its first 208 bytes: its length is only worked out, from the size.
    let file = std::fs::read(committed("tones-44100-stereo-vbr.mp3")).unwrap()[208..].to_vec();
    let length = whole(file.clone()).len() as u64 / 2;
    let mut opened = open(file);
    assert_eq!(opened.seek(10_000_000).unwrap(), length);
}

// nornheim: SOFT-97
#[test]
fn variable_bit_rate_file_that_states_no_length_is_told_within_a_tenth_of_its_length() {
    let file = std::fs::read(committed("tones-44100-stereo-vbr.mp3")).unwrap()[208..].to_vec();
    let length = whole(file.clone()).len() as u64 / 2;
    let told = open(file).info().samples.unwrap();
    assert!(
        told.abs_diff(length) < length / 10,
        "{told} told of {length}"
    );
}

// nornheim: SOFT-101
#[test]
fn file_with_frames_cut_out_of_its_middle_is_shorter_by_those_frames_only() {
    let file = bare();
    let starts = frame_starts(&file);
    // The frames after the cut reach back for data that is gone. They are
    // given as silence and not left out, so three frames are missing and
    // no more.
    let mut damaged = file[..starts[20]].to_vec();
    damaged.extend_from_slice(&file[starts[23]..]);
    assert_eq!(whole(damaged).len(), whole(file).len() - 3 * FRAME * 2);
}

// nornheim: SOFT-101
#[test]
fn file_cut_from_the_middle_of_another_begins_with_its_first_frame_that_decodes() {
    let file = bare();
    let starts = frame_starts(&file);
    let straight = whole(file.clone());
    let cut = whole(file[starts[10]..].to_vec());
    // The last twenty frames are those of the whole file.
    let last = 20 * FRAME * 2;
    assert_eq!(cut[cut.len() - last..], straight[straight.len() - last..]);
}

// nornheim: SOFT-101
#[test]
fn seek_in_a_file_cut_from_the_middle_of_another_is_exact_before_anything_is_played() {
    let file = bare();
    let starts = frame_starts(&file);
    let cut = file[starts[10]..].to_vec();
    let straight = whole(cut.clone());
    let mut opened = open(cut);
    opened.seek(7000).unwrap();
    assert_eq!(next(&mut opened, 4096), straight[7000 * 2..][..4096 * 2]);
}
