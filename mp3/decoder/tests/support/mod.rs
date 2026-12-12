//! What the tests of whole files share: opening and decoding them, and the
//! signals the committed files were encoded from.

#![allow(dead_code, reason = "each test binary uses its own part of this")]

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use softaux_mp3::Mp3;

/// A file of `tests/files/`.
pub fn committed(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/files")
        .join(name)
}

pub fn open(path: &Path, tags_only: bool) -> Mp3<BufReader<File>> {
    Mp3::open(BufReader::new(File::open(path).unwrap()), tags_only).unwrap()
}

/// Everything from where the file is to its end, one value for each
/// channel in turn.
pub fn rest(file: &mut Mp3<BufReader<File>>) -> Vec<f32> {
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

pub fn decoded(path: &Path) -> Vec<f32> {
    rest(&mut open(path, false))
}

/// The signal `tests/files/make.py` calls `tones`: 440 Hz, and 660 Hz in
/// the second channel, at 0.4.
pub fn tones(rate: u32, channels: usize, samples: usize) -> Vec<f32> {
    (0..samples)
        .flat_map(|n| {
            (0..channels).map(move |channel| {
                let pitch = if channel == 0 { 440.0 } else { 660.0 };
                let turn = 2.0 * std::f64::consts::PI * pitch * n as f64 / f64::from(rate);
                (0.4 * turn.sin()) as f32
            })
        })
        .collect()
}

/// The root mean square of the difference between two signals of one
/// length.
pub fn rms_apart(one: &[f32], other: &[f32]) -> f64 {
    assert_eq!(one.len(), other.len(), "the signals differ in length");
    let sum: f64 = one
        .iter()
        .zip(other)
        .map(|(&one, &other)| (f64::from(one) - f64::from(other)).powi(2))
        .sum();
    (sum / one.len().max(1) as f64).sqrt()
}

/// The largest difference between two signals of one length.
pub fn most_apart(one: &[f32], other: &[f32]) -> f32 {
    assert_eq!(one.len(), other.len(), "the signals differ in length");
    one.iter()
        .zip(other)
        .map(|(one, other)| (one - other).abs())
        .fold(0.0, f32::max)
}
