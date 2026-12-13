//! The low-pass filters the conversion is made of, worked out from what is
//! asked of them.
//!
//! Every filter here is a windowed sinc with a Kaiser window: the ideal
//! low-pass filter, cut to a length and shaped so that what it lets through
//! is flat and what it stops is at least [`STOPPED_DB`] down. The length
//! follows from how much room there is between the two, by Kaiser's own
//! rule of thumb.
//!
//! All of them have an odd number of taps and are the same read from either
//! end, so each delays what passes through it by a whole number of its
//! input samples, the same for every pitch.

use std::f64::consts::PI;

/// What every filter lets through untouched: up to here, in Hz.
pub const PASSED_HZ: f64 = 20_000.0;

/// How far down a filter takes what it is to stop, in decibels. Ten more
/// than what is promised of the whole conversion, since the stages' own
/// leftovers add up.
pub const STOPPED_DB: f64 = 110.0;

/// The modified Bessel function of the first kind and order zero, which the
/// Kaiser window is made of.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let quarter = x * x / 4.0;
    for k in 1..200 {
        term *= quarter / f64::from(k * k);
        sum += term;
        if term < sum * 1e-18 {
            break;
        }
    }
    sum
}

/// How many taps a filter needs to get from passing to stopping within
/// `room`, a width as a part of the rate the filter runs at.
fn taps_needed(room: f64) -> usize {
    ((STOPPED_DB - 8.0) / (2.285 * 2.0 * PI * room)).ceil() as usize + 1
}

/// A low-pass filter of `taps` taps, an odd number, for a signal at `rate`:
/// flat up to `passed` and stopping from `stopped`, both in Hz. Its taps
/// sum to one.
fn low_pass(taps: usize, rate: f64, passed: f64, stopped: f64) -> Vec<f64> {
    debug_assert!(taps % 2 == 1, "an odd number of taps");
    // Halfway between passing and stopping, as a part of the rate.
    let cut = (passed + stopped) / 2.0 / rate;
    let beta = 0.1102 * (STOPPED_DB - 8.7);
    let middle = (taps - 1) as f64 / 2.0;
    let mut filter: Vec<f64> = (0..taps)
        .map(|tap| {
            let from_middle = tap as f64 - middle;
            let sinc = if from_middle == 0.0 {
                2.0 * cut
            } else {
                (2.0 * PI * cut * from_middle).sin() / (PI * from_middle)
            };
            let across = from_middle / middle;
            let window = bessel_i0(beta * (1.0 - across * across).sqrt()) / bessel_i0(beta);
            sinc * window
        })
        .collect();
    let sum: f64 = filter.iter().sum();
    for tap in &mut filter {
        *tap /= sum;
    }
    filter
}

/// The filter that halves a rate: for a signal at `rate`, flat up to
/// [`PASSED_HZ`] and stopping everything that halving the rate would bring
/// down into the lowest `kept` Hz.
pub fn halving(rate: f64, kept: f64) -> Vec<f64> {
    let stopped = rate / 2.0 - kept;
    let taps = taps_needed((stopped - PASSED_HZ) / rate) | 1;
    low_pass(taps, rate, PASSED_HZ, stopped)
}

/// What the taps of the first filter sum to: they are whole numbers, so
/// that what it makes of a byte pattern is exact.
pub const FIRST_SUM: i32 = 1 << 28;

/// The filter that takes the bits themselves, at `rate`, to an eighth of
/// their rate, with the same demands as [`halving`].
///
/// Its taps are whole numbers that sum to [`FIRST_SUM`]. There are eight to
/// a byte, for a whole and even number of bytes, and the first is zero: the
/// filter proper has one tap fewer, an odd number, and its middle is at the
/// start of a byte.
///
/// Every eighth tap, from any of the eight places in a byte, sums to the
/// same. That makes the filter's answer to any pattern that repeats every
/// byte exactly the pattern's mean: a byte with four bits set, repeated,
/// which is what silence is in DSD, comes out as exactly zero.
pub fn first(rate: f64, kept: f64) -> Vec<i32> {
    let stopped = rate / 8.0 - kept;
    let needed = taps_needed((stopped - PASSED_HZ) / rate);
    // The fewest bytes, an even number of them, that hold the taps needed
    // and the zero before them.
    let bytes = (needed + 1).div_ceil(16) * 2;
    let filter = low_pass(bytes * 8 - 1, rate, PASSED_HZ, stopped);
    let mut taps = vec![0_i32; bytes * 8];
    for (tap, value) in taps[1..].iter_mut().zip(&filter) {
        *tap = (value * f64::from(FIRST_SUM)).round() as i32;
    }
    // Rounding, and the filter not being perfect, leave the eight sums a
    // little apart. Each is made up at its tap nearest the middle, where
    // the taps are largest and the change smallest beside them. The place
    // half a byte from the middle has two such taps, one on each side, and
    // its sum is even, as is what it should be: they share what is missing,
    // and the filter stays the same read from either end.
    let middle = bytes * 4;
    for place in 0..8 {
        let sum: i32 = taps.iter().skip(place).step_by(8).sum();
        let missing = FIRST_SUM / 8 - sum;
        match place {
            0..4 => taps[middle + place] += missing,
            4 => {
                taps[middle + 4] += missing / 2;
                taps[middle - 4] += missing / 2;
            }
            _ => taps[middle + place - 8] += missing,
        }
    }
    taps
}

/// How much of a tone at `pitch` Hz a filter lets through, when the filter
/// runs at `rate`: 1 is all of it.
pub fn gain(filter: &[f64], rate: f64, pitch: f64) -> f64 {
    let turn = 2.0 * PI * pitch / rate;
    let (mut real, mut imaginary) = (0.0, 0.0);
    for (tap, value) in filter.iter().enumerate() {
        real += value * (turn * tap as f64).cos();
        imaginary += value * (turn * tap as f64).sin();
    }
    real.hypot(imaginary)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DSD64: f64 = 2_822_400.0;

    fn decibels(gain: f64) -> f64 {
        20.0 * gain.log10()
    }

    #[test]
    fn halving_filter_has_an_odd_number_of_taps() {
        assert_eq!(halving(176_400.0, 44_100.0).len() % 2, 1);
    }

    #[test]
    fn halving_filter_passes_twenty_kilohertz_within_a_thousandth_of_a_decibel() {
        let filter = halving(176_400.0, 44_100.0);

        let passed = decibels(gain(&filter, 176_400.0, 20_000.0));

        assert!(passed.abs() < 0.001, "{passed} dB at 20 kHz");
    }

    #[test]
    fn halving_filter_takes_what_it_stops_down_by_a_hundred_and_five_decibels() {
        let filter = halving(176_400.0, 44_100.0);

        // From where it is to stop, to half its rate.
        let loudest = (0..=441)
            .map(|step| 44_100.0 + f64::from(step) * 100.0)
            .map(|pitch| decibels(gain(&filter, 176_400.0, pitch)))
            .fold(f64::MIN, f64::max);

        assert!(loudest < -105.0, "{loudest} dB at the loudest");
    }

    #[test]
    fn first_filter_fills_an_even_number_of_bytes() {
        assert_eq!(first(DSD64, 44_100.0).len() % 16, 0);
    }

    #[test]
    fn first_filter_begins_with_a_zero() {
        assert_eq!(first(DSD64, 44_100.0)[0], 0);
    }

    #[test]
    fn first_filter_is_the_same_read_from_either_end_of_its_taps_after_the_zero() {
        let taps = first(DSD64, 44_100.0);

        let backwards: Vec<i32> = taps[1..].iter().rev().copied().collect();

        assert_eq!(backwards, &taps[1..]);
    }

    #[test]
    fn first_filter_sums_to_the_same_from_each_of_the_eight_places_in_a_byte() {
        let taps = first(DSD64, 44_100.0);

        let sums: Vec<i32> = (0..8)
            .map(|place| taps.iter().skip(place).step_by(8).sum())
            .collect();

        assert_eq!(sums, [FIRST_SUM / 8; 8]);
    }

    #[test]
    fn first_filter_takes_what_it_stops_down_by_a_hundred_and_five_decibels() {
        let taps: Vec<f64> = first(DSD64, 44_100.0)
            .iter()
            .map(|tap| f64::from(*tap) / f64::from(FIRST_SUM))
            .collect();

        // From where it is to stop, to half the bits' rate.
        let from = DSD64 / 8.0 - 44_100.0;
        let loudest = (0..=1000)
            .map(|step| from + f64::from(step) * (DSD64 / 2.0 - from) / 1000.0)
            .map(|pitch| decibels(gain(&taps, DSD64, pitch)))
            .fold(f64::MIN, f64::max);

        assert!(loudest < -105.0, "{loudest} dB at the loudest");
    }
}
