//! The committed test files, which `tests/files/make.py` encoded from
//! signals worked out there and again here: what they decode to, where
//! their audio begins and ends, and seeking in them.

mod support;

use support::{committed, decoded, most_apart, open, rest, rms_apart, tones};

/// The files that have an information frame: name, sample rate, channels
/// and the length of the signal they were encoded from.
const STATED: [(&str, u32, usize, usize); 4] = [
    ("tones-44100-stereo-vbr.mp3", 44_100, 2, 44_100),
    ("tones-48000-joint-cbr.mp3", 48_000, 2, 48_000),
    ("tones-22050-mono-vbr.mp3", 22_050, 1, 22_050),
    ("tones-11025-mono-vbr.mp3", 11_025, 1, 11_025),
];

/// Constant bit rate, and no information frame.
const BARE: &str = "tones-44100-stereo-cbr-bare.mp3";
/// Silence with one sample of 0.9 at sample 3000, 30,000 samples long.
const CLICK: &str = "click-44100-mono-vbr.mp3";

/// What an encoder and the decoder add before the audio: LAME's 576
/// samples and the decoder's 529.
const ADDED_AT_THE_START: usize = 576 + 529;

/// How far from the signal a decoded tone may be, as a root mean square.
/// MP3 is lossy, and LAME turns a constant bit rate file down by a
/// twentieth; this is some way above what both come to and far below what
/// a wrong sample rate, channel order or position would give.
const LOSSY: f64 = 0.03;

/// How far the decoded file is from the signal it was encoded from.
fn apart_from_its_signal(file: (&str, u32, usize, usize)) -> f64 {
    let (name, rate, channels, samples) = file;
    rms_apart(&decoded(&committed(name)), &tones(rate, channels, samples))
}

// nornheim: SOFT-98
#[test]
fn mpeg_1_file_decodes_to_the_signal_it_was_encoded_from() {
    assert!(apart_from_its_signal(STATED[0]) < LOSSY);
}

// nornheim: SOFT-98
#[test]
fn joint_stereo_file_decodes_to_the_signal_it_was_encoded_from() {
    assert!(apart_from_its_signal(STATED[1]) < LOSSY);
}

// nornheim: SOFT-98
#[test]
fn mpeg_2_file_decodes_to_the_signal_it_was_encoded_from() {
    assert!(apart_from_its_signal(STATED[2]) < LOSSY);
}

// nornheim: SOFT-98
#[test]
fn mpeg_2_5_file_decodes_to_the_signal_it_was_encoded_from() {
    assert!(apart_from_its_signal(STATED[3]) < LOSSY);
}

// nornheim: SOFT-99
#[test]
fn file_that_states_what_was_added_decodes_to_the_length_of_its_signal() {
    let lengths: Vec<usize> = STATED
        .iter()
        .map(|&(name, _, channels, _)| decoded(&committed(name)).len() / channels)
        .collect();
    assert_eq!(lengths, [44_100, 48_000, 22_050, 11_025]);
}

// nornheim: SOFT-99
#[test]
fn click_in_the_signal_comes_out_at_the_sample_it_was_put_at() {
    let audio = decoded(&committed(CLICK));
    let loudest = (0..audio.len())
        .max_by(|&one, &other| audio[one].abs().total_cmp(&audio[other].abs()))
        .unwrap();
    assert_eq!(loudest, 3000);
}

// nornheim: SOFT-99
#[test]
fn file_without_an_information_frame_plays_what_was_added_before_its_signal() {
    let audio = decoded(&committed(BARE));
    let signal = tones(44_100, 2, 44_100);
    let after = &audio[ADDED_AT_THE_START * 2..][..signal.len()];
    assert!(rms_apart(after, &signal) < LOSSY);
}

// nornheim: SOFT-97
#[test]
fn length_told_is_the_length_decoded() {
    let files = STATED.iter().map(|file| file.0).chain([BARE, CLICK]);
    let wrong: Vec<&str> = files
        .filter(|name| {
            let path = committed(name);
            let info = open(&path, false).info();
            let samples = decoded(&path).len() as u64 / u64::from(info.channels);
            info.samples != Some(samples)
        })
        .collect();
    assert_eq!(wrong, [] as [&str; 0]);
}

// nornheim: SOFT-97
#[test]
fn file_opened_for_its_tags_only_tells_the_same_as_one_opened_to_play() {
    let files = STATED.iter().map(|file| file.0).chain([BARE, CLICK]);
    let differing: Vec<&str> = files
        .filter(|name| {
            let path = committed(name);
            open(&path, true).info() != open(&path, false).info()
        })
        .collect();
    assert_eq!(differing, [] as [&str; 0]);
}

/// The files to seek in, and targets in each: the start, around the edge
/// of the first MP3 frames, inside a frame, and in the last frame.
fn seek_targets() -> Vec<(&'static str, u64)> {
    let files = STATED.iter().map(|file| file.0).chain([BARE]);
    files
        .flat_map(|name| {
            let length = open(&committed(name), true).info().samples.unwrap();
            [0, 1, 575, 576, 1151, 1152, 5000, length - 10]
                .into_iter()
                .map(move |target| (name, target))
        })
        .collect()
}

// nornheim: SOFT-100
#[test]
fn audio_after_a_seek_is_that_of_a_straight_decode_from_the_same_sample() {
    let differing: Vec<(&str, u64)> = seek_targets()
        .into_iter()
        .filter(|&(name, target)| {
            let path = committed(name);
            let whole = decoded(&path);
            let mut file = open(&path, false);
            let channels = file.info().channels as usize;
            file.seek(target).unwrap();
            let after = rest(&mut file);
            let straight = &whole[target as usize * channels..];
            after.len() != straight.len() || most_apart(&after, straight) != 0.0
        })
        .collect();
    assert_eq!(differing, []);
}

// nornheim: SOFT-100
#[test]
fn seek_returns_the_sample_asked_for() {
    let mut file = open(&committed(STATED[0].0), false);
    assert_eq!(file.seek(12_345).unwrap(), 12_345);
}

// nornheim: SOFT-100
#[test]
fn seek_beyond_the_end_returns_the_length() {
    let mut file = open(&committed(STATED[0].0), false);
    assert_eq!(file.seek(1_000_000).unwrap(), 44_100);
}

// nornheim: SOFT-100
#[test]
fn decoding_after_a_seek_to_the_end_gives_nothing() {
    let mut file = open(&committed(STATED[0].0), false);
    file.seek(44_100).unwrap();
    assert_eq!(file.read(&mut [0.0; 256]).unwrap(), 0);
}

// nornheim: SOFT-100
#[test]
fn seek_back_to_the_start_after_playing_gives_the_whole_file_again() {
    let path = committed(CLICK);
    let mut file = open(&path, false);
    let first = rest(&mut file);
    file.seek(0).unwrap();
    assert_eq!(rest(&mut file), first);
}

// nornheim: SOFT-101
#[test]
fn file_cut_in_the_middle_of_an_mp3_frame_plays_its_whole_frames() {
    let whole = std::fs::read(committed(BARE)).unwrap();
    // 128 kbit/s at 44.1 kHz: frames of 417 or 418 bytes. Ten and a half.
    let cut = &whole[..4390];
    let mut file = softaux_mp3::Mp3::open(std::io::Cursor::new(cut), false).unwrap();
    let mut audio = vec![0.0; 40_000];
    let mut values = 0;
    loop {
        let read = file.read(&mut audio[values..]).unwrap();
        if read == 0 {
            break;
        }
        values += read;
    }
    assert_eq!(values, 10 * 1152 * 2);
}

/// The bare file with 3000 bytes that are no MP3 frame put in after its
/// twentieth frame, decoded. The file's frames are 417 bytes, or 418 when
/// the header's padding bit says so.
fn damaged_in_its_middle() -> Vec<f32> {
    let whole = std::fs::read(committed(BARE)).unwrap();
    let mut at = 0;
    for _ in 0..20 {
        at += 417 + usize::from(whole[at + 2] >> 1 & 1);
    }
    let mut damaged = whole[..at].to_vec();
    damaged.extend_from_slice(&[0x55; 3000]);
    damaged.extend_from_slice(&whole[at..]);
    let mut file = softaux_mp3::Mp3::open(std::io::Cursor::new(damaged), false).unwrap();
    let mut audio = Vec::new();
    let mut piece = [0.0; 4096];
    loop {
        let read = file.read(&mut piece).unwrap();
        if read == 0 {
            return audio;
        }
        audio.extend_from_slice(&piece[..read]);
    }
}

// nornheim: SOFT-101
#[test]
fn file_with_other_bytes_in_its_middle_plays_the_audio_before_them() {
    let whole = decoded(&committed(BARE));
    let before = 19 * 1152 * 2;
    assert_eq!(damaged_in_its_middle()[..before], whole[..before]);
}

// nornheim: SOFT-101
#[test]
fn file_with_other_bytes_in_its_middle_plays_the_audio_after_them() {
    let whole = decoded(&committed(BARE));
    let damaged = damaged_in_its_middle();
    let last = 10 * 1152 * 2;
    assert_eq!(damaged[damaged.len() - last..], whole[whole.len() - last..]);
}
