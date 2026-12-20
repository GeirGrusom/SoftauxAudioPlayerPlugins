//! The decoder beside another's: `ffmpeg`, which reads and writes WAV
//! files of every form.
//!
//! These need `ffmpeg` installed, so they are ignored unless asked for:
//!
//! ```text
//! cargo test -p softaux-wav --test reference -- --ignored
//! ```
//!
//! Uncompressed audio has one right answer, so the two are compared value
//! for value and must be the same.

mod support;

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use softaux_wav::Info;
use softaux_wav_testing::{File, PCM, float32, float64, in_turn, sine, whole};

use support::*;

/// A name of its own for each call: the tests run side by side.
fn temporary(extension: &str) -> PathBuf {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    std::env::temp_dir().join(format!(
        "softaux-wav-{}-{}.{extension}",
        std::process::id(),
        CALLS.fetch_add(1, Relaxed)
    ))
}

fn ffmpeg(arguments: &[&str]) -> Vec<u8> {
    let ran = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(arguments)
        .output()
        .expect("ffmpeg is installed");
    assert!(
        ran.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
    ran.stdout
}

/// What `ffmpeg` makes of a file, as 32-bit float.
fn by_ffmpeg(file: &[u8]) -> Vec<f32> {
    let path = temporary("wav");
    std::fs::write(&path, file).unwrap();
    let audio = ffmpeg(&["-i", path.to_str().unwrap(), "-f", "f32le", "-"]);
    std::fs::remove_file(&path).unwrap();
    audio
        .as_chunks::<4>()
        .0
        .iter()
        .map(|value| f32::from_le_bytes(*value))
        .collect()
}

/// A file `ffmpeg` writes: a tenth of a second of a sine, with a title.
fn written_by_ffmpeg(codec: &str, channels: u32, sample_rate: u32) -> Vec<u8> {
    let path = temporary("wav");
    let source = format!("sine=frequency=440:sample_rate={sample_rate}:duration=0.1");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        &source,
        "-ac",
        &channels.to_string(),
        "-c:a",
        codec,
        "-metadata",
        "title=Blue",
        path.to_str().unwrap(),
    ]);
    let file = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    file
}

/// A fifth of a second of two tones in two channels, as whole numbers of
/// `bits` bits.
fn tones(bits: u32) -> Vec<i32> {
    in_turn(&[
        sine(44_100, 440.0, 0.9, bits, 8820),
        sine(44_100, 1234.5, 0.6, bits, 8820),
    ])
}

/// What a file of whole numbers of `bits` bits is played as, here and by
/// `ffmpeg`.
fn both(bits: u16) -> (Vec<f32>, Vec<f32>) {
    let bytes = usize::from(bits / 8);
    let file = File::pcm(2, 44_100, bits, whole(&tones(u32::from(bits)), bytes)).bytes();
    (played(&file), by_ffmpeg(&file))
}

// nornheim: SOFT-134/AC1
#[test]
#[ignore = "needs ffmpeg"]
fn eight_bit_file_is_played_as_ffmpeg_plays_it() {
    let (ours, theirs) = both(8);

    assert_eq!(ours, theirs);
}

// nornheim: SOFT-134/AC1
#[test]
#[ignore = "needs ffmpeg"]
fn sixteen_bit_file_is_played_as_ffmpeg_plays_it() {
    let (ours, theirs) = both(16);

    assert_eq!(ours, theirs);
}

// nornheim: SOFT-134/AC1
#[test]
#[ignore = "needs ffmpeg"]
fn twenty_four_bit_file_is_played_as_ffmpeg_plays_it() {
    let (ours, theirs) = both(24);

    assert_eq!(ours, theirs);
}

// nornheim: SOFT-134/AC1
#[test]
#[ignore = "needs ffmpeg"]
fn thirty_two_bit_file_is_played_as_ffmpeg_plays_it() {
    let (ours, theirs) = both(32);

    assert_eq!(ours, theirs);
}

// nornheim: SOFT-134/AC1
#[test]
#[ignore = "needs ffmpeg"]
fn thirty_two_bit_float_file_is_played_as_ffmpeg_plays_it() {
    let values: Vec<f32> = tones(24)
        .iter()
        .map(|value| *value as f32 / 8_388_608.0)
        .collect();
    let file = File::float(2, 44_100, 32, float32(&values)).bytes();

    assert_eq!(played(&file), by_ffmpeg(&file));
}

// nornheim: SOFT-134/AC1
#[test]
#[ignore = "needs ffmpeg"]
fn sixty_four_bit_float_file_is_played_as_ffmpeg_plays_it() {
    let values: Vec<f64> = tones(32)
        .iter()
        .map(|value| f64::from(*value) / 2_147_483_648.0)
        .collect();
    let file = File::float(2, 44_100, 64, float64(&values)).bytes();

    assert_eq!(played(&file), by_ffmpeg(&file));
}

// nornheim: SOFT-134/AC5
#[test]
#[ignore = "needs ffmpeg"]
fn six_channel_file_is_played_as_ffmpeg_plays_it() {
    let channels: Vec<Vec<i32>> = (1..=6)
        .map(|channel| sine(48_000, 200.0 * f64::from(channel), 0.5, 24, 4800))
        .collect();
    let file = File::extensible(PCM, 6, 48_000, 24, 24, whole(&in_turn(&channels), 3)).bytes();

    assert_eq!(played(&file), by_ffmpeg(&file));
}

// nornheim: SOFT-133/AC2
#[test]
#[ignore = "needs ffmpeg"]
fn sixteen_bit_file_written_by_ffmpeg_is_read_for_what_it_was_written_as() {
    let file = written_by_ffmpeg("pcm_s16le", 2, 44_100);

    assert_eq!(
        open(&file).info(),
        Info {
            sample_rate: 44_100,
            channels: 2,
            frames: 4410,
            bits: 16,
            float: false,
            bit_rate: 1_411_200,
        }
    );
}

// nornheim: SOFT-133/AC2
#[test]
#[ignore = "needs ffmpeg"]
fn six_channel_24_bit_file_written_by_ffmpeg_is_read_for_what_it_was_written_as() {
    // More than two channels: ffmpeg writes the extensible header.
    let file = written_by_ffmpeg("pcm_s24le", 6, 96_000);

    assert_eq!(
        open(&file).info(),
        Info {
            sample_rate: 96_000,
            channels: 6,
            frames: 9600,
            bits: 24,
            float: false,
            bit_rate: 13_824_000,
        }
    );
}

// nornheim: SOFT-133/AC2
#[test]
#[ignore = "needs ffmpeg"]
fn float_file_written_by_ffmpeg_is_read_for_what_it_was_written_as() {
    let file = written_by_ffmpeg("pcm_f32le", 1, 48_000);

    assert_eq!(
        open(&file).info(),
        Info {
            sample_rate: 48_000,
            channels: 1,
            frames: 4800,
            bits: 32,
            float: true,
            bit_rate: 1_536_000,
        }
    );
}

// nornheim: SOFT-133/AC2
#[test]
#[ignore = "needs ffmpeg"]
fn file_written_by_ffmpeg_is_played_as_ffmpeg_plays_it() {
    let file = written_by_ffmpeg("pcm_s24le", 2, 44_100);

    assert_eq!(played(&file), by_ffmpeg(&file));
}

// nornheim: SOFT-137/AC1
#[test]
#[ignore = "needs ffmpeg"]
fn title_ffmpeg_writes_is_read_as_the_title() {
    let file = written_by_ffmpeg("pcm_s16le", 2, 44_100);

    let title = open(&file)
        .tags()
        .iter()
        .find(|tag| tag.key == "title")
        .map(|tag| tag.value.clone());
    assert_eq!(title.as_deref(), Some("Blue"));
}
