//! The conversion beside another converter's: `ffmpeg`, which reads DSF
//! files and converts DSD with filters of its own.
//!
//! These need `ffmpeg` installed, so they are ignored unless asked for:
//!
//! ```text
//! cargo test -p softaux-dsd --test reference -- --ignored
//! ```
//!
//! The two are compared by what a tone comes out as, and not value for
//! value. The filters differ, so what is left of the bits' noise above the
//! range we hear differs, and `ffmpeg` gives its audio about a frame later
//! than where it is in the file.

mod support;

use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use softaux_dsd::Rate;

use support::*;

/// What `ffmpeg` makes of a file: one channel at 88.2 kHz.
fn by_ffmpeg(file: &[u8]) -> Vec<f32> {
    // A name of its own for each call: the tests run side by side.
    static CALLS: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "softaux-dsd-{}-{}.dsf",
        std::process::id(),
        CALLS.fetch_add(1, Relaxed)
    ));
    std::fs::write(&path, file).unwrap();
    let ran = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args(["-f", "f32le", "-ar", "88200", "-"])
        .output();
    std::fs::remove_file(&path).unwrap();
    let ran = ran.expect("ffmpeg is installed");
    assert!(
        ran.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
    ran.stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|value| f32::from_le_bytes(*value))
        .collect()
}

/// Half a second of a sine of 1 kHz at 0.5, in DSD64.
fn tone() -> Vec<u8> {
    sine_file(DSD64, 1000.0, 0.5, u64::from(DSD64) / 2)
}

// nornheim: SOFT-115
#[test]
#[ignore = "needs ffmpeg"]
fn tone_comes_out_within_a_twentieth_of_a_decibel_of_the_level_ffmpeg_gives_it() {
    let file = tone();

    // The middle three tenths of a second, a whole number of turns.
    let ours = level(&played(&file, Rate::Twice)[8820..35_280], 88_200, 1000.0);
    let theirs = level(&by_ffmpeg(&file)[8820..35_280], 88_200, 1000.0);

    let apart = decibels(ours / theirs);
    assert!(apart.abs() < 0.05, "{apart} dB apart");
}

// nornheim: SOFT-115
#[test]
#[ignore = "needs ffmpeg"]
fn file_comes_out_as_long_as_ffmpeg_makes_it() {
    let file = tone();

    assert_eq!(played(&file, Rate::Twice).len(), by_ffmpeg(&file).len());
}
