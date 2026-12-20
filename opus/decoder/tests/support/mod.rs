//! The test streams of the Opus standard, and the comparison it defines.
#![allow(dead_code, reason = "each test file uses its own part of this")]

use std::path::{Path, PathBuf};

pub mod files;

/// The numbers of the test streams.
pub const STREAMS: std::ops::RangeInclusive<u32> = 1..=12;

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../opus-test-files")
}

/// A packet of a test stream, with what the encoder's arithmetic ended it
/// with.
pub struct Packet {
    pub data: Vec<u8>,
    pub final_range: u32,
}

/// The packets of a test stream. Each is written as its length, its final
/// range, and its bytes, with the highest byte of each number first.
pub fn packets(stream: u32) -> Vec<Packet> {
    let bytes = read(&format!("testvector{stream:02}.bit"));
    let number = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    let mut packets = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let length = number(at) as usize;
        let data = at + 8..at + 8 + length;
        packets.push(Packet {
            final_range: number(at + 4),
            data: bytes[data.clone()].to_vec(),
        });
        at = data.end;
    }
    packets
}

/// The reference decoder's audio for a test stream, as 16-bit samples with
/// the two channels side by side. `name` is empty for what it gives in
/// stereo, and `m` for what is compared with in mono.
pub fn reference(stream: u32, name: &str) -> Vec<f32> {
    read(&format!("testvector{stream:02}{name}.dec"))
        .as_chunks()
        .0
        .iter()
        .map(|sample| f32::from(i16::from_le_bytes(*sample)))
        .collect()
}

fn read(name: &str) -> Vec<u8> {
    let path = directory().join(name);
    std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}; run ci/fetch-opus-test-files.sh",
            path.display()
        )
    })
}

/// A sample as the reference files hold them.
pub fn to_16_bits(sample: f32) -> f32 {
    (sample * 32_768.0)
        .clamp(-32_768.0, 32_767.0)
        .round_ties_even()
}

/// The bands the spectrum is compared in: the first bin of each, of 100 Hz,
/// and the one after the last.
const BANDS: [usize; 22] = [
    0, 2, 4, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 40, 48, 56, 68, 80, 96, 120, 156, 200,
];
const BINS: usize = 200;
const WINDOW: usize = 480;
const STEP: usize = 120;

type Spectrum = [f32; BINS];

/// The power at each bin of every window of one channel.
fn spectra(samples: &[f32]) -> Vec<Spectrum> {
    use std::f32::consts::TAU;
    let shape: Vec<f32> = (0..WINDOW)
        .map(|at| 0.5 - 0.5 * (TAU / (WINDOW as f32 - 1.0) * at as f32).cos())
        .collect();
    let turns: Vec<(f32, f32)> = (0..WINDOW)
        .map(|at| (TAU / WINDOW as f32 * at as f32).sin_cos())
        .collect();
    samples
        .windows(WINDOW)
        .step_by(STEP)
        .map(|window| {
            std::array::from_fn(|bin| {
                let (mut re, mut im) = (0.0_f32, 0.0_f32);
                for (at, (sample, shape)) in window.iter().zip(&shape).enumerate() {
                    let (sin, cos) = turns[at * bin % WINDOW];
                    re += cos * sample * shape;
                    im -= sin * sample * shape;
                }
                re * re + im * im + 100_000.0
            })
        })
        .collect()
}

/// How near some audio at 48 kHz is to the reference, by the comparison of
/// the standard: `opus_compare.c` in appendix A of RFC 6716. 100 is the
/// same, and below 0 does not pass. Both have their channels side by side,
/// with samples in the range of 16 bits.
///
/// What differs counts by how well it would be heard: less near loud parts
/// of the reference, in pitch and in time.
pub fn quality(reference: &[f32], audio: &[f32], channels: usize) -> f64 {
    assert_eq!(reference.len(), audio.len(), "both are as long");
    let each = |samples: &[f32]| -> Vec<Vec<Spectrum>> {
        (0..channels)
            .map(|channel| {
                let one: Vec<f32> = samples
                    .iter()
                    .skip(channel)
                    .step_by(channels)
                    .copied()
                    .collect();
                spectra(&one)
            })
            .collect()
    };
    let (mut wanted, mut given) = (each(reference), each(audio));
    let windows = wanted[0].len();

    // What the reference covers up, by band.
    let mut covered = vec![[0.0_f32; 21]; channels];
    for window in 0..windows {
        let before = covered.clone();
        for (channel, covered) in covered.iter_mut().enumerate() {
            for (band, covered) in covered.iter_mut().enumerate() {
                let bins = BANDS[band]..BANDS[band + 1];
                let width = bins.len() as f32;
                *covered = wanted[channel][window][bins].iter().sum::<f32>() / width;
            }
            for band in 1..21 {
                covered[band] += 0.1 * covered[band - 1];
            }
            for band in (0..20).rev() {
                covered[band] += 0.03 * covered[band + 1];
            }
            for band in 0..21 {
                covered[band] += 0.5 * before[channel][band];
            }
        }
        if let [left, right] = covered.as_mut_slice() {
            for (left, right) in left.iter_mut().zip(right) {
                (*left, *right) = (*left + 0.01 * *right, *right + 0.01 * *left);
            }
        }
        for (channel, covered) in covered.iter().enumerate() {
            for (band, covered) in covered.iter().enumerate() {
                for bin in BANDS[band]..BANDS[band + 1] {
                    wanted[channel][window][bin] += 0.1 * covered;
                    given[channel][window][bin] += 0.1 * covered;
                }
            }
        }
    }

    // Each window is taken with the one before it.
    let mut error = 0.0_f64;
    for window in 0..windows {
        let mut in_window = 0.0_f64;
        for band in 0..21 {
            let mut in_band = 0.0_f64;
            for bin in BANDS[band]..BANDS[band + 1] {
                for (wanted, given) in wanted.iter().zip(&given) {
                    let pair = |spectra: &[Spectrum]| {
                        spectra[window][bin]
                            + window.checked_sub(1).map_or(0.0, |w| spectra[w][bin])
                    };
                    let ratio = f64::from(pair(given) / pair(wanted));
                    // The two halves of Opus meet at 8 kHz.
                    let weight = match bin {
                        80 => 0.01,
                        79 | 81 => 0.1,
                        _ => 1.0,
                    };
                    in_band += weight * (ratio - ratio.ln() - 1.0);
                }
            }
            in_band /= ((BANDS[band + 1] - BANDS[band]) * channels) as f64;
            in_window += in_band * in_band;
        }
        error += (in_window / 21.0).powi(4);
    }
    let error = (error / windows as f64).powf(1.0 / 16.0);
    100.0 * (1.0 - 0.5 * (1.0 + error).ln() / 1.13_f64.ln())
}
