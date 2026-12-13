//! Seeking: what follows a seek is what follows the same frame when the
//! file is played from its start, value for value.

mod support;

use softaux_dsd::{Dsf, Rate};
use softaux_dsd_testing::{Bits, File, modulate, sine};

use support::*;

/// A fifth of a second in two channels, each with its own tone.
fn tones() -> Vec<u8> {
    let samples = u64::from(DSD64) / 5;
    File::new(
        DSD64,
        vec![
            modulate(sine(DSD64, 440.0, 0.5, samples)),
            modulate(sine(DSD64, 660.0, 0.4, samples)),
        ],
        Bits::LowestFirst,
    )
    .bytes()
}

/// What is played after a seek to `frame`.
fn played_from(file: &[u8], rate: Rate, frame: u64) -> Vec<f32> {
    let mut opened = open(file, rate);
    opened.seek(frame).unwrap();
    rest(&mut opened)
}

// nornheim: SOFT-114
#[test]
fn seek_into_the_file_is_followed_by_the_same_values_as_playing_from_the_start() {
    let file = tones();
    let straight = played(&file, Rate::Twice);

    let after = played_from(&file, Rate::Twice, 9000);

    assert_eq!(after, &straight[9000 * 2..]);
}

// nornheim: SOFT-114
#[test]
fn seek_at_the_rate_of_352_8_khz_is_followed_by_the_same_values_as_playing_from_the_start() {
    let file = tones();
    let straight = played(&file, Rate::EightTimes);

    let after = played_from(&file, Rate::EightTimes, 36_001);

    assert_eq!(after, &straight[36_001 * 2..]);
}

// nornheim: SOFT-114
#[test]
fn seek_in_dsd256_is_followed_by_the_same_values_as_playing_from_the_start() {
    let samples = u64::from(DSD64) * 4 / 10;
    let bits = modulate(sine(DSD64 * 4, 440.0, 0.5, samples));
    let file = File::new(DSD64 * 4, vec![bits], Bits::HighestFirst).bytes();
    let straight = played(&file, Rate::Twice);

    let after = played_from(&file, Rate::Twice, 5000);

    assert_eq!(after, &straight[5000..]);
}

// nornheim: SOFT-114
#[test]
fn seek_to_each_of_the_first_hundred_frames_is_followed_by_the_same_values_as_playing_from_the_start()
 {
    // Nearer the start than the filters are long, and on both sides of
    // where that stops being so.
    let file = tones();
    let straight = played(&file, Rate::Twice);

    let first_that_differs = (0..100)
        .find(|frame| played_from(&file, Rate::Twice, *frame) != straight[*frame as usize * 2..]);

    assert_eq!(first_that_differs, None);
}

// nornheim: SOFT-114
#[test]
fn seek_to_the_first_frame_after_playing_gives_the_start_of_the_file_again() {
    let file = tones();
    let mut opened = open(&file, Rate::Twice);
    let mut first = [0.0; 2000];
    opened.read(&mut first).unwrap();
    let read = opened.read(&mut [0.0; 3000]).unwrap();
    assert!(read > 0, "the file is longer than what was read first");

    opened.seek(0).unwrap();
    let mut again = [0.0; 2000];
    opened.read(&mut again).unwrap();

    assert_eq!(again, first);
}

// nornheim: SOFT-114
#[test]
fn seek_beyond_the_end_reaches_the_end_where_a_read_gives_nothing() {
    let file = tones();
    let mut opened = open(&file, Rate::Twice);
    let frames = opened.info().frames;

    let reached = opened.seek(frames + 1000).unwrap();
    let read = opened.read(&mut [0.0; 64]).unwrap();

    assert_eq!((reached, read), (frames, 0));
}

// nornheim: SOFT-114
#[test]
fn seek_reaches_the_frame_asked_for() {
    let file = tones();
    let mut opened = open(&file, Rate::Twice);

    assert_eq!(opened.seek(12_345).unwrap(), 12_345);
}

// nornheim: SOFT-114
#[test]
fn seek_reads_the_file_from_the_block_that_holds_the_run_up_and_on_from_there() {
    // Frame 9000 is at byte 36000 of each channel, in the ninth block of
    // 4096. The run-up is some hundred bytes, so it begins in that block,
    // which for two channels is 8 * 8192 bytes into the audio, after the 92
    // bytes before it.
    let (watched, reads) = Watched::new(tones());
    let mut opened = Dsf::open(watched, false, Rate::Twice).unwrap();
    reads.borrow_mut().clear();

    opened.seek(9000).unwrap();
    opened.read(&mut [0.0; 2]).unwrap();

    assert_eq!(*reads.borrow(), [(92 + 8 * 8192, 8192)]);
}
