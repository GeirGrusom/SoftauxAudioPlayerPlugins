//! What the tests of whole files share: making a file of a signal, playing
//! it, and measuring what comes out.

#![allow(dead_code, reason = "each test binary uses its own part of this")]

use std::io::Cursor;

use softaux_dsd::{Dsf, Rate};
use softaux_dsd_testing::{Bits, File, modulate, sine};

pub const DSD64: u32 = 2_822_400;

/// A file of one channel holding a sine, the lowest bit first.
pub fn sine_file(dsd_rate: u32, pitch: f64, level: f64, samples: u64) -> Vec<u8> {
    File::new(
        dsd_rate,
        vec![modulate(sine(dsd_rate, pitch, level, samples))],
        Bits::LowestFirst,
    )
    .bytes()
}

pub fn open(file: &[u8], rate: Rate) -> Dsf<Cursor<&[u8]>> {
    Dsf::open(Cursor::new(file), false, rate).unwrap()
}

/// Everything from where the file is to its end, one value for each
/// channel in turn.
pub fn rest(file: &mut Dsf<Cursor<&[u8]>>) -> Vec<f32> {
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

pub fn played(file: &[u8], rate: Rate) -> Vec<f32> {
    rest(&mut open(file, rate))
}

/// One channel of audio that has one value for each channel in turn.
pub fn channel(audio: &[f32], channels: usize, which: usize) -> Vec<f32> {
    audio
        .iter()
        .skip(which)
        .step_by(channels)
        .copied()
        .collect()
}

/// How strong a tone of `pitch` Hz is in a signal at `rate`: the level of
/// the sine that fits it best. The signal should hold a whole number of
/// the tone's turns.
pub fn level(signal: &[f32], rate: u32, pitch: f64) -> f64 {
    let turn = 2.0 * std::f64::consts::PI * pitch / f64::from(rate);
    let (mut with_sine, mut with_cosine) = (0.0, 0.0);
    for (at, value) in signal.iter().enumerate() {
        with_sine += f64::from(*value) * (turn * at as f64).sin();
        with_cosine += f64::from(*value) * (turn * at as f64).cos();
    }
    2.0 * with_sine.hypot(with_cosine) / signal.len() as f64
}

pub fn decibels(ratio: f64) -> f64 {
    20.0 * ratio.log10()
}

/// The largest difference between a signal and a sine that starts with it.
pub fn furthest_from_sine(signal: &[f32], rate: u32, pitch: f64, level: f64) -> f64 {
    sine(rate, pitch, level, signal.len() as u64)
        .zip(signal)
        .map(|(expected, value)| (f64::from(*value) - expected).abs())
        .fold(0.0, f64::max)
}

/// A file of one channel of DSD silence with a burst in it: `length` bits
/// set in a row from the sample `at`.
pub fn click_file(samples: usize, at: usize, length: usize) -> File {
    let mut bits = silence(samples);
    for bit in &mut bits[at..at + length] {
        *bit = true;
    }
    File::new(DSD64, vec![bits], Bits::LowestFirst)
}

/// DSD silence: the bits of the byte 0x69, the lowest first, repeated.
pub fn silence(samples: usize) -> Vec<bool> {
    (0..samples)
        .map(|sample| 0x69 >> (sample % 8) & 1 == 1)
        .collect()
}

/// Where a signal is furthest from zero.
pub fn peak(signal: &[f32]) -> usize {
    let mut peak = 0;
    for (at, value) in signal.iter().enumerate() {
        if value.abs() > signal[peak].abs() {
            peak = at;
        }
    }
    peak
}

/// The places a source was read at: where each stretch began and how long
/// it was, in the order they were read. Reads that follow one another are
/// one stretch.
pub type Reads = std::rc::Rc<std::cell::RefCell<Vec<(u64, u64)>>>;

/// A file in memory that keeps where it was read.
pub struct Watched {
    file: Cursor<Vec<u8>>,
    reads: Reads,
}

impl Watched {
    pub fn new(file: Vec<u8>) -> (Self, Reads) {
        let reads = Reads::default();
        let watched = Self {
            file: Cursor::new(file),
            reads: reads.clone(),
        };
        (watched, reads)
    }
}

impl std::io::Read for Watched {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let at = self.file.position();
        let read = self.file.read(buffer)?;
        if read > 0 {
            let mut reads = self.reads.borrow_mut();
            match reads.last_mut() {
                Some((began, length)) if *began + *length == at => *length += read as u64,
                _ => reads.push((at, read as u64)),
            }
        }
        Ok(read)
    }
}

impl std::io::Seek for Watched {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.file.seek(to)
    }
}
