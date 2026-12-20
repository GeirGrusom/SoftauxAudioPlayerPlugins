//! Going to a frame: the next read begins with it.

mod support;

use softaux_wav::Wav;
use softaux_wav_testing::{File, PCM, whole};

use support::*;

/// 1000 frames of 24-bit audio in three channels, each sample its own
/// number, after a chunk of odd length.
fn thousand() -> Vec<u8> {
    let values: Vec<i32> = (0..3000).map(|value| value * 1021 - 1_500_000).collect();
    let mut file = File::extensible(PCM, 3, 48_000, 24, 24, whole(&values, 3));
    file.before.push((*b"junk", vec![1; 13]));
    file.bytes()
}

// nornheim: SOFT-136/AC1
#[test]
fn read_after_a_seek_gives_what_playing_from_the_start_gives_from_that_frame() {
    let file = thousand();
    let from_start = played(&file);

    let after_seeks: Vec<Vec<f32>> = [0, 1, 499, 500, 998]
        .into_iter()
        .map(|frame| {
            let mut file = open(&file);
            file.seek(frame).unwrap();
            rest(&mut file)
        })
        .collect();

    let expected: Vec<Vec<f32>> = [0, 1, 499, 500, 998]
        .into_iter()
        .map(|frame| from_start[frame * 3..].to_vec())
        .collect();
    assert_eq!(after_seeks, expected);
}

// nornheim: SOFT-136/AC1
#[test]
fn seek_back_after_playing_to_the_end_plays_from_that_frame_again() {
    let file = thousand();
    let from_start = played(&file);
    let mut file = open(&file);
    rest(&mut file);

    file.seek(250).unwrap();

    assert_eq!(rest(&mut file), from_start[750..]);
}

// nornheim: SOFT-136/AC1
#[test]
fn seek_gives_the_frame_it_went_to() {
    let file = thousand();

    assert_eq!(open(&file).seek(640).unwrap(), 640);
}

// nornheim: SOFT-136/AC2
#[test]
fn seek_to_the_last_frame_gives_that_one_frame() {
    let file = thousand();
    let from_start = played(&file);
    let mut file = open(&file);

    file.seek(999).unwrap();

    assert_eq!(rest(&mut file), from_start[2997..]);
}

// nornheim: SOFT-136/AC3
#[test]
fn seek_beyond_the_end_goes_to_the_end_and_says_so() {
    let file = thousand();

    assert_eq!(open(&file).seek(5000).unwrap(), 1000);
}

// nornheim: SOFT-136/AC3
#[test]
fn read_after_a_seek_beyond_the_end_gives_no_values() {
    let file = thousand();
    let mut file = open(&file);
    file.seek(5000).unwrap();

    let mut frames = [0.0; 30];
    assert_eq!(file.read(&mut frames).unwrap(), 0);
}

// nornheim: SOFT-136/AC4
#[test]
fn seek_and_the_read_after_it_read_from_the_source_once() {
    let (source, count) = counted(thousand());
    let mut file = Wav::open(source, false).unwrap();
    let before = count.reads.get();

    file.seek(700).unwrap();
    let mut frames = [0.0; 300];
    file.read(&mut frames).unwrap();

    assert_eq!(count.reads.get() - before, 1);
}
