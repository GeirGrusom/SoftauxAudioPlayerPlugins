//! What the conversion makes of DSD: the level and pitch of what it lets
//! through, how far down it takes what it stops, silence, and the same for
//! every rate of DSD and of PCM.
//!
//! The DSD is made here, from sines, by the modulator of the testing crate.

mod support;

use softaux_dsd::Rate;
use softaux_dsd::convert::Plan;
use softaux_dsd_testing::{Bits, File};

use support::*;

/// How far, in decibels, a sine of 0.5 at `pitch` in DSD at `dsd_rate` is
/// from 0.5 when it has been brought to PCM at `rate`. Measured over the
/// middle half of a fifth of a second, which holds a whole number of turns
/// of every pitch used here.
fn level_off(dsd_rate: u32, rate: Rate, pitch: f64) -> f64 {
    let file = sine_file(dsd_rate, pitch, 0.5, u64::from(dsd_rate) / 5);
    let audio = played(&file, rate);
    let middle = &audio[audio.len() / 4..audio.len() * 3 / 4];
    decibels(level(middle, rate.hz(), pitch) / 0.5)
}

/// The loudest, in decibels, that the plan lets through of anything the
/// lowering of the rate brings down to below 20 kHz: every pitch within
/// 20 kHz of a multiple of the PCM rate, in steps of 250 Hz up to half the
/// bits' rate.
fn loudest_brought_down(dsd_rate: u32, pcm_rate: u32) -> f64 {
    let plan = Plan::new(dsd_rate, pcm_rate);
    let pcm = f64::from(pcm_rate);
    let mut loudest = f64::MIN;
    let mut pitch = pcm - 20_000.0;
    while pitch <= f64::from(dsd_rate) / 2.0 {
        let from_multiple = (pitch / pcm).round() * pcm - pitch;
        if from_multiple.abs() <= 20_000.0 {
            loudest = loudest.max(decibels(plan.gain(pitch)));
        }
        pitch += 250.0;
    }
    loudest
}

// nornheim: SOFT-112
#[test]
fn sine_at_half_the_range_of_the_bits_comes_out_peaking_at_a_half_at_88_2_khz() {
    let off = level_off(DSD64, Rate::Twice, 1000.0);

    assert!(off.abs() < 0.1, "{off} dB from 0.5");
}

// nornheim: SOFT-112
#[test]
fn sine_at_half_the_range_of_the_bits_comes_out_peaking_at_a_half_at_176_4_khz() {
    let off = level_off(DSD64, Rate::FourTimes, 1000.0);

    assert!(off.abs() < 0.1, "{off} dB from 0.5");
}

// nornheim: SOFT-112
#[test]
fn sine_at_half_the_range_of_the_bits_comes_out_peaking_at_a_half_at_352_8_khz() {
    let off = level_off(DSD64, Rate::EightTimes, 1000.0);

    assert!(off.abs() < 0.1, "{off} dB from 0.5");
}

// nornheim: SOFT-112
#[test]
fn sines_from_20_hz_to_20_khz_come_out_within_a_tenth_of_a_decibel_of_one_at_1_khz() {
    let reference = level_off(DSD64, Rate::Twice, 1000.0);

    let furthest = [20.0, 100.0, 5000.0, 10_000.0, 15_000.0, 20_000.0]
        .map(|pitch| (level_off(DSD64, Rate::Twice, pitch) - reference).abs())
        .into_iter()
        .fold(0.0, f64::max);

    assert!(furthest < 0.1, "{furthest} dB at the furthest");
}

// nornheim: SOFT-112
#[test]
fn sine_of_20_khz_comes_out_within_a_tenth_of_a_decibel_at_the_higher_rates() {
    let furthest = [Rate::FourTimes, Rate::EightTimes]
        .map(|rate| level_off(DSD64, rate, 20_000.0).abs())
        .into_iter()
        .fold(0.0, f64::max);

    assert!(furthest < 0.1, "{furthest} dB at the furthest");
}

// nornheim: SOFT-112
#[test]
fn what_would_land_below_20_khz_is_taken_down_by_a_hundred_decibels_at_88_2_khz() {
    let loudest = loudest_brought_down(DSD64, 88_200);

    assert!(loudest < -100.0, "{loudest} dB at the loudest");
}

// nornheim: SOFT-112
#[test]
fn what_would_land_below_20_khz_is_taken_down_by_a_hundred_decibels_at_176_4_khz() {
    let loudest = loudest_brought_down(DSD64, 176_400);

    assert!(loudest < -100.0, "{loudest} dB at the loudest");
}

// nornheim: SOFT-112
#[test]
fn what_would_land_below_20_khz_is_taken_down_by_a_hundred_decibels_at_352_8_khz() {
    let loudest = loudest_brought_down(DSD64, 352_800);

    assert!(loudest < -100.0, "{loudest} dB at the loudest");
}

// nornheim: SOFT-113
#[test]
fn what_would_land_below_20_khz_is_taken_down_by_a_hundred_decibels_from_every_dsd_rate() {
    let loudest = [2, 4, 8]
        .map(|times| loudest_brought_down(DSD64 * times, 88_200))
        .into_iter()
        .fold(f64::MIN, f64::max);

    assert!(loudest < -100.0, "{loudest} dB at the loudest");
}

// nornheim: SOFT-112
#[test]
fn dsd_silence_comes_out_as_zeroes() {
    let file = File::new(DSD64, vec![silence(80_000)], Bits::LowestFirst).bytes();

    let audio = played(&file, Rate::Twice);

    assert_eq!(audio, vec![0.0; 2500]);
}

// nornheim: SOFT-112
#[test]
fn burst_comes_out_at_its_sample_divided_by_the_rate_lowering_at_every_pcm_rate() {
    // Eight bits, which is one frame at the highest rate, around sample
    // 16000.
    let file = click_file(40_000, 16_000 - 4, 8).bytes();

    let peaks =
        [Rate::Twice, Rate::FourTimes, Rate::EightTimes].map(|rate| peak(&played(&file, rate)));

    assert_eq!(peaks, [500, 1000, 2000]);
}

// nornheim: SOFT-113
#[test]
fn sine_in_dsd128_comes_out_at_its_level() {
    let off = level_off(DSD64 * 2, Rate::Twice, 1000.0);

    assert!(off.abs() < 0.1, "{off} dB from 0.5");
}

// nornheim: SOFT-113
#[test]
fn sine_in_dsd256_comes_out_at_its_level() {
    let off = level_off(DSD64 * 4, Rate::Twice, 1000.0);

    assert!(off.abs() < 0.1, "{off} dB from 0.5");
}

// nornheim: SOFT-113
#[test]
fn sine_in_dsd512_comes_out_at_its_level() {
    let off = level_off(DSD64 * 8, Rate::Twice, 1000.0);

    assert!(off.abs() < 0.1, "{off} dB from 0.5");
}

// nornheim: SOFT-113
#[test]
fn files_of_the_four_dsd_rates_are_named_by_how_many_times_the_cd_rate_they_are() {
    let names = [1, 2, 4, 8].map(|times| {
        let file = File::new(DSD64 * times, vec![silence(8000)], Bits::LowestFirst).bytes();
        open(&file, Rate::Twice).info().name()
    });

    assert_eq!(names, ["DSD64", "DSD128", "DSD256", "DSD512"]);
}

// nornheim: SOFT-113
#[test]
fn files_of_the_four_dsd_rates_come_out_at_the_pcm_rate_and_as_long_as_they_report() {
    // A hundredth of a second of each: 882 frames at 88.2 kHz.
    let lengths = [1, 2, 4, 8].map(|times| {
        let samples = (DSD64 * times / 100) as usize;
        let file = File::new(DSD64 * times, vec![silence(samples)], Bits::LowestFirst).bytes();
        let info = open(&file, Rate::Twice).info();
        (
            info.sample_rate,
            info.frames,
            played(&file, Rate::Twice).len(),
        )
    });

    assert_eq!(lengths, [(88_200, 882, 882); 4]);
}
