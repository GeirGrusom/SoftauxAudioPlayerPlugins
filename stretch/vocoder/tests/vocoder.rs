//! The phase vocoder from the outside: what goes in, what comes out, and
//! where in the input it says its output is from.

use std::f64::consts::PI;

use softaux_stretch_vocoder::{Rate, Stretched, Stretcher};

const SAMPLE_RATE: u32 = 48_000;
/// Frames given at a time, as the player gives them.
const BLOCK: usize = 4096;

fn at(tempo: f64, pitch: f64) -> Rate {
    Rate { tempo, pitch }
}

/// A tone of `seconds` at `frequency`, at half of full scale.
fn tone(frequency: f64, seconds: f64) -> Vec<f32> {
    let frames = (seconds * f64::from(SAMPLE_RATE)) as usize;
    (0..frames)
        .map(|frame| {
            (0.5 * (2.0 * PI * frequency * frame as f64 / f64::from(SAMPLE_RATE)).sin()) as f32
        })
        .collect()
}

/// What came of stretching: every block returned, in order.
struct Run {
    blocks: Vec<Stretched>,
    channels: usize,
}

impl Run {
    /// One channel of everything returned.
    fn channel(&self, channel: usize) -> Vec<f32> {
        self.blocks
            .iter()
            .flat_map(|block| {
                let frames = block.samples.len() / self.channels;
                block.samples[channel * frames..][..frames].to_vec()
            })
            .collect()
    }
}

/// Stretches `channels`, each a channel's samples, block by block, and
/// drains at the end.
fn stretched(channels: &[Vec<f32>], rate: Rate) -> Run {
    let mut stretcher = Stretcher::new(SAMPLE_RATE, channels.len());
    let frames = channels[0].len();
    let mut blocks = Vec::new();
    for start in (0..frames).step_by(BLOCK) {
        let end = (start + BLOCK).min(frames);
        let block: Vec<f32> = channels
            .iter()
            .flat_map(|channel| channel[start..end].to_vec())
            .collect();
        blocks.push(stretcher.process(&block, rate));
    }
    blocks.push(stretcher.drain(rate));
    Run {
        blocks,
        channels: channels.len(),
    }
}

fn mono(samples: &[f32], rate: Rate) -> Vec<f32> {
    stretched(&[samples.to_vec()], rate).channel(0)
}

/// The middle half of a signal: away from where it starts and stops.
fn middle(samples: &[f32]) -> &[f32] {
    &samples[samples.len() / 4..samples.len() * 3 / 4]
}

/// The frequency of a tone, from how often it crosses zero going up.
fn frequency_of(samples: &[f32]) -> f64 {
    let crossings: Vec<f64> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] < 0.0 && pair[1] >= 0.0)
        // Where between the two samples the crossing is.
        .map(|(index, pair)| index as f64 + f64::from(-pair[0] / (pair[1] - pair[0])))
        .collect();
    let periods = (crossings.len() - 1) as f64;
    periods * f64::from(SAMPLE_RATE) / (crossings[crossings.len() - 1] - crossings[0])
}

/// The level of a signal: the root of its mean square, in decibels.
fn level_of(samples: &[f32]) -> f64 {
    let mean = samples
        .iter()
        .map(|sample| f64::from(*sample).powi(2))
        .sum::<f64>()
        / samples.len() as f64;
    10.0 * mean.log10()
}

/// The level of a tone at half of full scale.
const TONE_LEVEL: f64 = -9.03;

fn assert_within(what: &str, value: f64, expected: f64, tolerance: f64) {
    assert!(
        (value - expected).abs() <= tolerance,
        "{what} is {value}; {expected} was expected, to within {tolerance}"
    );
}

// Tempo

// nornheim: SOFT-68/AC1
#[test]
fn tone_at_half_tempo_comes_out_twice_as_long() {
    let out = mono(&tone(440.0, 2.0), at(0.5, 1.0));

    assert_within("the length", out.len() as f64, 192_000.0, 4.0);
}

// nornheim: SOFT-68/AC1
#[test]
fn tone_at_half_tempo_keeps_its_frequency() {
    let out = mono(&tone(440.0, 2.0), at(0.5, 1.0));

    assert_within("the frequency", frequency_of(middle(&out)), 440.0, 1.0);
}

// nornheim: SOFT-68/AC1
#[test]
fn tone_at_half_tempo_keeps_its_level() {
    let out = mono(&tone(440.0, 2.0), at(0.5, 1.0));

    assert_within("the level", level_of(middle(&out)), TONE_LEVEL, 1.0);
}

// nornheim: SOFT-68/AC2
#[test]
fn tone_at_double_tempo_comes_out_half_as_long() {
    let out = mono(&tone(440.0, 2.0), at(2.0, 1.0));

    assert_within("the length", out.len() as f64, 48_000.0, 4.0);
}

// nornheim: SOFT-68/AC2
#[test]
fn tone_at_double_tempo_keeps_its_frequency() {
    let out = mono(&tone(440.0, 2.0), at(2.0, 1.0));

    assert_within("the frequency", frequency_of(middle(&out)), 440.0, 1.0);
}

// nornheim: SOFT-68/AC2
#[test]
fn tone_at_double_tempo_keeps_its_level() {
    let out = mono(&tone(440.0, 2.0), at(2.0, 1.0));

    assert_within("the level", level_of(middle(&out)), TONE_LEVEL, 1.0);
}

// nornheim: SOFT-68/AC1
#[test]
fn low_tone_at_a_tempo_between_keeps_its_frequency() {
    let out = mono(&tone(82.4, 3.0), at(0.8, 1.0));

    assert_within("the frequency", frequency_of(middle(&out)), 82.4, 1.0);
}

// Pitch

// nornheim: SOFT-68/AC3
#[test]
fn tone_raised_an_octave_comes_out_as_long_as_it_went_in() {
    let out = mono(&tone(440.0, 2.0), at(1.0, 2.0));

    assert_within("the length", out.len() as f64, 96_000.0, 4.0);
}

// nornheim: SOFT-68/AC3
#[test]
fn tone_raised_an_octave_comes_out_at_twice_its_frequency() {
    let out = mono(&tone(440.0, 2.0), at(1.0, 2.0));

    assert_within("the frequency", frequency_of(middle(&out)), 880.0, 2.0);
}

// nornheim: SOFT-68/AC3
#[test]
fn tone_raised_an_octave_keeps_its_level() {
    let out = mono(&tone(440.0, 2.0), at(1.0, 2.0));

    assert_within("the level", level_of(middle(&out)), TONE_LEVEL, 1.0);
}

// nornheim: SOFT-68/AC3
#[test]
fn tone_lowered_an_octave_comes_out_at_half_its_frequency() {
    let out = mono(&tone(440.0, 2.0), at(1.0, 0.5));

    assert_within("the frequency", frequency_of(middle(&out)), 220.0, 2.0);
}

// nornheim: SOFT-68/AC3
#[test]
fn tone_lowered_an_octave_keeps_its_level() {
    let out = mono(&tone(440.0, 2.0), at(1.0, 0.5));

    assert_within("the level", level_of(middle(&out)), TONE_LEVEL, 1.0);
}

// nornheim: SOFT-68/AC3
#[test]
fn tone_raised_a_semitone_comes_out_a_semitone_higher() {
    let semitone = 2f64.powf(1.0 / 12.0);

    let out = mono(&tone(440.0, 2.0), at(1.0, semitone));

    assert_within(
        "the frequency",
        frequency_of(middle(&out)),
        440.0 * semitone,
        2.0,
    );
}

// Both

// nornheim: SOFT-68/AC4
#[test]
fn tone_slowed_and_raised_has_the_length_the_tempo_asks_for() {
    let out = mono(&tone(440.0, 2.0), at(0.75, 1.5));

    assert_within("the length", out.len() as f64, 128_000.0, 4.0);
}

// nornheim: SOFT-68/AC4
#[test]
fn tone_slowed_and_raised_has_the_frequency_the_pitch_asks_for() {
    let out = mono(&tone(440.0, 2.0), at(0.75, 1.5));

    assert_within("the frequency", frequency_of(middle(&out)), 660.0, 2.0);
}

// Unchanged, silence, clicks, channels

// nornheim: SOFT-68/AC5
#[test]
fn audio_with_tempo_and_pitch_unchanged_comes_out_as_it_went_in() {
    let input = tone(440.0, 1.0);

    let out = mono(&input, Rate::UNCHANGED);

    let worst = out
        .iter()
        .zip(&input)
        .map(|(out, input)| (out - input).abs())
        .fold(0.0f32, f32::max);
    assert!(
        out.len() == input.len() && worst < 1e-4,
        "{} frames came of {}, and the largest difference was {worst}",
        out.len(),
        input.len()
    );
}

// nornheim: SOFT-68/AC6
#[test]
fn silence_comes_out_as_silence() {
    let out = mono(&vec![0.0; 48_000], at(0.5, 1.5));

    assert_eq!(out.iter().copied().fold(0.0f32, f32::max), 0.0);
}

// nornheim: SOFT-68/AC7
#[test]
fn click_at_half_tempo_comes_out_at_twice_its_time() {
    let mut input = vec![0.0f32; 96_000];
    input[30_000] = 1.0;

    let out = mono(&input, at(0.5, 1.0));

    let loudest = (0..out.len())
        .max_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs()))
        .unwrap();
    // Ten milliseconds.
    assert_within("the click's place", loudest as f64, 60_000.0, 480.0);
}

// nornheim: SOFT-68/AC7
#[test]
fn click_at_double_tempo_comes_out_at_half_its_time() {
    let mut input = vec![0.0f32; 96_000];
    input[30_000] = 1.0;

    let out = mono(&input, at(2.0, 1.0));

    let loudest = (0..out.len())
        .max_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs()))
        .unwrap();
    assert_within("the click's place", loudest as f64, 15_000.0, 480.0);
}

// nornheim: SOFT-68/AC8
#[test]
fn two_channels_that_hold_the_same_audio_come_out_the_same() {
    let input = tone(440.0, 1.0);

    let run = stretched(&[input.clone(), input], at(0.75, 1.25));

    assert_eq!(run.channel(0), run.channel(1));
}

// nornheim: SOFT-68/AC8
#[test]
fn channels_in_opposite_phase_come_out_in_opposite_phase() {
    let input = tone(440.0, 1.0);
    let opposite: Vec<f32> = input.iter().map(|sample| -sample).collect();

    let run = stretched(&[input, opposite], at(0.75, 1.0));

    let worst = run
        .channel(0)
        .iter()
        .zip(run.channel(1))
        .map(|(left, right)| (left + right).abs())
        .fold(0.0f32, f32::max);
    assert!(worst < 1e-5, "the channels' sum reached {worst}");
}

// nornheim: SOFT-68/AC8
#[test]
fn tone_in_one_channel_only_leaves_the_other_silent() {
    let run = stretched(&[tone(440.0, 1.0), vec![0.0; 48_000]], at(0.75, 1.0));

    assert_eq!(run.channel(1).iter().copied().fold(0.0f32, f32::max), 0.0);
}

// Length and position

// nornheim: SOFT-68/AC9
#[test]
fn length_over_a_minute_is_the_inputs_divided_by_the_tempo() {
    let out = mono(&tone(440.0, 60.0), at(0.75, 1.0));

    assert_within("the length", out.len() as f64, 3_840_000.0, 100.0);
}

// nornheim: SOFT-68/AC9
#[test]
fn length_over_a_minute_with_the_pitch_changed_too_is_the_inputs_divided_by_the_tempo() {
    let out = mono(&tone(440.0, 60.0), at(1.25, 0.8));

    assert_within("the length", out.len() as f64, 2_304_000.0, 100.0);
}

/// For each block that holds frames: the position it was given with, and
/// how many frames had been returned before it.
fn positions(run: &Run) -> Vec<(f64, usize)> {
    let mut before = 0;
    let mut positions = Vec::new();
    for block in &run.blocks {
        let frames = block.samples.len() / run.channels;
        if frames > 0 {
            positions.push((block.position, before));
        }
        before += frames;
    }
    positions
}

// nornheim: SOFT-68/AC10
#[test]
fn position_of_each_block_is_where_its_first_frame_is_from_to_within_a_window() {
    let run = stretched(&[tone(440.0, 5.0)], at(0.5, 1.0));

    // At half tempo the frame after `n` others is from frame n / 2.
    let furthest_off = positions(&run)
        .iter()
        .map(|(position, before)| (position - *before as f64 * 0.5).abs())
        .fold(0.0f64, f64::max);
    assert!(
        furthest_off <= 2048.0,
        "a position was {furthest_off} frames off"
    );
}

// nornheim: SOFT-68/AC10
#[test]
fn position_with_the_pitch_changed_is_where_the_first_frame_is_from_to_within_a_window() {
    let run = stretched(&[tone(440.0, 5.0)], at(2.0, 1.5));

    let furthest_off = positions(&run)
        .iter()
        .map(|(position, before)| (position - *before as f64 * 2.0).abs())
        .fold(0.0f64, f64::max);
    assert!(
        furthest_off <= 2048.0,
        "a position was {furthest_off} frames off"
    );
}

// nornheim: SOFT-68/AC10
#[test]
fn position_moves_forward_from_block_to_block() {
    let run = stretched(&[tone(440.0, 5.0)], at(1.5, 0.75));

    let positions: Vec<f64> = positions(&run)
        .iter()
        .map(|(position, _)| *position)
        .collect();
    let sorted = {
        let mut sorted = positions.clone();
        sorted.sort_by(f64::total_cmp);
        sorted
    };
    assert_eq!(positions, sorted);
}

// nornheim: SOFT-68/AC10
#[test]
fn position_of_the_first_block_is_the_start_of_the_input() {
    let run = stretched(&[tone(440.0, 5.0)], at(0.5, 1.0));

    assert_eq!(positions(&run)[0], (0.0, 0));
}

// nornheim: SOFT-68/AC10
#[test]
fn position_is_never_beyond_the_input_given() {
    let mut stretcher = Stretcher::new(SAMPLE_RATE, 1);
    let input = tone(440.0, 5.0);
    let mut given = 0;
    let mut beyond = Vec::new();
    for block in input.chunks(BLOCK) {
        given += block.len();
        let out = stretcher.process(block, at(2.0, 1.0));
        if !out.samples.is_empty() && out.position > given as f64 {
            beyond.push((out.position, given));
        }
    }

    assert_eq!(beyond, []);
}

// Draining and resetting

// nornheim: SOFT-68
#[test]
fn drain_after_a_drain_returns_no_frames() {
    let mut stretcher = Stretcher::new(SAMPLE_RATE, 1);
    stretcher.process(&tone(440.0, 1.0), at(0.5, 1.0));
    stretcher.drain(at(0.5, 1.0));

    let again = stretcher.drain(at(0.5, 1.0));

    assert_eq!(again.samples, Vec::<f32>::new());
}

// nornheim: SOFT-68
#[test]
fn output_after_a_reset_is_that_of_a_new_stretcher() {
    let input = tone(440.0, 1.0);
    let mut used = Stretcher::new(SAMPLE_RATE, 1);
    used.process(&tone(1000.0, 1.0), at(0.5, 1.0));
    used.reset();

    let after_reset = used.process(&input, at(0.5, 1.0));

    let new = Stretcher::new(SAMPLE_RATE, 1).process(&input, at(0.5, 1.0));
    assert_eq!(after_reset, new);
}

// nornheim: SOFT-68
#[test]
fn rate_far_outside_what_is_acted_on_is_brought_inside() {
    // A tempo of 100 is taken as the fastest there is, 4.
    let out = mono(&tone(440.0, 4.0), at(100.0, 1.0));

    assert_within("the length", out.len() as f64, 48_000.0, 4.0);
}
