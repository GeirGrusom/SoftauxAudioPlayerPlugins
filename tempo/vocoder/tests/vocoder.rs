//! The phase vocoder from the outside: what goes in, what comes out, and
//! how much of what it is given it reads for what it writes.

use std::f64::consts::PI;

use softaux_tempo_vocoder::{Rate, Stretcher};

const SAMPLE_RATE: u32 = 48_000;
/// Frames given at a time, and the most taken back at a time, as the player
/// does it.
const BLOCK: usize = 1024;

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

/// What came of stretching.
struct Run {
    /// Everything written, for each channel.
    channels: Vec<Vec<f32>>,
    /// Frames read and frames written, in total.
    read: usize,
    written: usize,
}

impl Run {
    fn channel(&self, channel: usize) -> &[f32] {
        &self.channels[channel]
    }
}

/// Gives the stretcher `channels`, each a channel's samples, as the player
/// gives an effect audio: a block at a time, with the frames it did not read
/// given again at the start of the next.
fn given(stretcher: &mut Stretcher, channels: &[Vec<f32>], rate: Rate) -> Run {
    let frames = channels[0].len();
    let mut run = Run {
        channels: vec![Vec::new(); channels.len()],
        read: 0,
        written: 0,
    };
    let mut output = Vec::with_capacity(BLOCK * channels.len());
    while run.read < frames {
        let end = (run.read + BLOCK).min(frames);
        let block: Vec<f32> = channels
            .iter()
            .flat_map(|channel| channel[run.read..end].to_vec())
            .collect();
        run.read += stretcher.process(&block, rate, BLOCK, &mut output);
        let written = output.len() / channels.len();
        for (channel, all) in run.channels.iter_mut().enumerate() {
            all.extend_from_slice(&output[channel * written..][..written]);
        }
        run.written += written;
    }
    run
}

/// `channels` through a new stretcher, followed by the silence the
/// stretcher says brings the last of them out.
fn stretched(channels: &[Vec<f32>], rate: Rate) -> Run {
    let mut stretcher = Stretcher::new(SAMPLE_RATE, channels.len());
    let silence = stretcher.latency_frames() + stretcher.tail_frames();
    let followed: Vec<Vec<f32>> = channels
        .iter()
        .map(|channel| {
            let mut channel = channel.clone();
            channel.resize(channel.len() + silence, 0.0);
            channel
        })
        .collect();
    given(&mut stretcher, &followed, rate)
}

/// One channel through a new stretcher: the frames that are its audio,
/// which are as many as it has divided by the tempo, without what the
/// silence after it gave.
fn mono(samples: &[f32], rate: Rate) -> Vec<f32> {
    let run = stretched(&[samples.to_vec()], rate);
    let frames = (samples.len() as f64 / rate.tempo).round() as usize;
    run.channel(0)[..frames].to_vec()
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

// What it reads for what it writes

/// How far from `read / tempo` the frames written are, after a minute of a
/// tone, in frames.
fn off_the_tempo_after_a_minute(rate: Rate) -> f64 {
    let mut stretcher = Stretcher::new(SAMPLE_RATE, 1);
    let run = given(&mut stretcher, &[tone(440.0, 60.0)], rate);
    (run.read as f64 / rate.tempo - run.written as f64).abs()
}

// nornheim: SOFT-78/AC2
#[test]
fn frames_written_over_a_minute_are_those_read_divided_by_the_tempo() {
    // To within what it holds: two windows.
    let off = off_the_tempo_after_a_minute(at(0.75, 1.0));

    assert!(off <= 4096.0, "{off} frames off");
}

// nornheim: SOFT-78/AC2
#[test]
fn frames_written_over_a_minute_with_the_pitch_changed_too_are_those_read_divided_by_the_tempo() {
    let off = off_the_tempo_after_a_minute(at(1.25, 0.8));

    assert!(off <= 4096.0, "{off} frames off");
}

// nornheim: SOFT-78/AC2
#[test]
fn frames_read_beyond_those_written_with_the_rate_unchanged_are_the_latency() {
    let mut stretcher = Stretcher::new(SAMPLE_RATE, 1);

    let run = given(&mut stretcher, &[tone(440.0, 10.0)], Rate::UNCHANGED);

    // It writes a hop at a time, so it holds the latency and less than a
    // hop of what the next takes.
    let held = run.read - run.written;
    let latency = stretcher.latency_frames();
    assert!(
        (latency..latency + 512).contains(&held),
        "it held {held} frames, and its latency is {latency}"
    );
}

// nornheim: SOFT-78/AC2
#[test]
fn call_writes_no_more_frames_than_there_is_room_for() {
    let mut stretcher = Stretcher::new(SAMPLE_RATE, 1);
    let input = tone(440.0, 1.0);
    let mut output = Vec::new();
    stretcher.process(&input[..4096], at(0.5, 1.0), 4096, &mut output);

    // At half tempo the 4096 frames given now make some 8192.
    stretcher.process(&input[4096..8192], at(0.5, 1.0), 100, &mut output);

    assert_eq!(output.len(), 100);
}

// nornheim: SOFT-78/AC2
#[test]
fn call_with_room_but_no_input_writes_what_the_input_before_it_left() {
    let mut stretcher = Stretcher::new(SAMPLE_RATE, 1);
    let input = tone(440.0, 1.0);
    let mut output = Vec::new();
    // Room for 100 frames only: most of what these frames make is left.
    stretcher.process(&input[..4096], at(0.5, 1.0), 4096, &mut output);
    stretcher.process(&input[4096..8192], at(0.5, 1.0), 100, &mut output);

    let read = stretcher.process(&[], at(0.5, 1.0), 4096, &mut output);

    assert_eq!((read, output.len() > 100), (0, true));
}

// nornheim: SOFT-78/AC3
#[test]
fn silence_of_the_latency_and_the_tail_brings_out_all_of_the_input_at_the_slowest_and_highest() {
    let run = stretched(&[tone(440.0, 1.0)], at(0.5, 2.0));

    assert!(run.written >= 96_000, "{} frames came out", run.written);
}

// nornheim: SOFT-78/AC3
#[test]
fn silence_of_the_latency_and_the_tail_brings_out_all_of_the_input_at_the_fastest_and_lowest() {
    let run = stretched(&[tone(440.0, 1.0)], at(2.0, 0.5));

    assert!(run.written >= 24_000, "{} frames came out", run.written);
}

// Buffers

// nornheim: SOFT-78/AC4
#[test]
fn output_buffer_with_room_for_a_call_is_not_moved_by_it() {
    let mut stretcher = Stretcher::new(SAMPLE_RATE, 2);
    let block = [tone(440.0, 0.1), tone(660.0, 0.1)].concat();
    let mut output = Vec::with_capacity(2 * 4800);
    let before = output.as_ptr();

    stretcher.process(&block, at(0.5, 1.5), 4800, &mut output);

    assert_eq!(output.as_ptr(), before);
}

// Resetting

// nornheim: SOFT-68
#[test]
fn output_after_a_reset_is_that_of_a_new_stretcher() {
    let input = vec![tone(440.0, 1.0)];
    let mut used = Stretcher::new(SAMPLE_RATE, 1);
    given(&mut used, &[tone(1000.0, 1.0)], at(0.5, 1.0));
    used.reset();

    let after_reset = given(&mut used, &input, at(0.5, 1.0));

    let new = given(&mut Stretcher::new(SAMPLE_RATE, 1), &input, at(0.5, 1.0));
    assert_eq!(after_reset.channels, new.channels);
}

// nornheim: SOFT-68
#[test]
fn rate_far_outside_what_is_acted_on_is_brought_inside() {
    // A tempo of 100 is taken as the fastest there is, 2.
    let mut stretcher = Stretcher::new(SAMPLE_RATE, 1);

    let run = given(&mut stretcher, &[tone(440.0, 4.0)], at(100.0, 1.0));

    let off = (run.read as f64 / 2.0 - run.written as f64).abs();
    assert!(off <= 4096.0, "{off} frames off half of what was read");
}
