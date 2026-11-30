//! The equalizer's filters: what a setting does to a tone, and how a
//! setting is approached.

use softaux_equalizer_filters::{BANDS, CENTRES, Equalizer, Settings, TAIL_SECONDS};

const RATE: u32 = 48_000;

/// Settings with one band at `gain` decibels and the rest at 0.
fn one_band(band: usize, gain: f32) -> Settings {
    let mut settings = Settings::default();
    settings.bands[band] = gain;
    settings
}

/// A sine of amplitude a half, of `frames` frames at `rate`.
fn sine(frequency: f64, frames: usize, rate: u32) -> Vec<f32> {
    (0..frames)
        .map(|frame| {
            let angle = 2.0 * std::f64::consts::PI * frequency * frame as f64 / f64::from(rate);
            (0.5 * angle.sin()) as f32
        })
        .collect()
}

/// The level of a signal: the root of its mean square, in decibels.
fn level(samples: &[f32]) -> f64 {
    let mean = samples
        .iter()
        .map(|sample| f64::from(*sample).powi(2))
        .sum::<f64>()
        / samples.len() as f64;
    10.0 * mean.log10()
}

/// How much a mono equalizer with `settings` at `rate` raises a tone of
/// `frequency`, in decibels, measured once it has settled: over the last
/// half of two seconds.
fn gain_at(settings: &Settings, frequency: f64, rate: u32) -> f64 {
    let frames = 2 * rate as usize;
    let input = sine(frequency, frames, rate);
    let mut output = input.clone();
    Equalizer::new(rate, 1, settings).process(&mut output, frames, 0..frames);
    level(&output[frames / 2..]) - level(&input[frames / 2..])
}

/// The largest step from one sample to the next.
fn largest_step(samples: &[f32]) -> f32 {
    samples
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

// What a setting does.

// nornheim: SOFT-57
#[test]
fn everything_at_0_db_gives_the_input_bit_for_bit() {
    let input = sine(440.0, 4800, RATE);
    let mut output = input.clone();

    Equalizer::new(RATE, 1, &Settings::default()).process(&mut output, 4800, 0..4800);

    assert!(output == input);
}

// nornheim: SOFT-57
#[test]
fn band_at_plus_12_db_raises_a_tone_at_its_centre_by_12_db() {
    let gain = gain_at(&one_band(5, 12.0), CENTRES[5], RATE);

    assert!((gain - 12.0).abs() < 0.1, "{gain} dB");
}

// nornheim: SOFT-57
#[test]
fn band_at_minus_12_db_lowers_a_tone_at_its_centre_by_12_db() {
    let gain = gain_at(&one_band(5, -12.0), CENTRES[5], RATE);

    assert!((gain + 12.0).abs() < 0.1, "{gain} dB");
}

// nornheim: SOFT-57
#[test]
fn every_band_raised_alone_raises_a_tone_at_its_centre_by_its_setting() {
    let off: Vec<(usize, f64)> = (0..BANDS)
        .map(|band| (band, gain_at(&one_band(band, 6.0), CENTRES[band], RATE)))
        .filter(|(_, gain)| (gain - 6.0).abs() >= 0.1)
        .collect();

    assert_eq!(off, []);
}

// nornheim: SOFT-57
#[test]
fn band_raised_leaves_a_tone_two_octaves_above_its_centre_within_1_db() {
    let gain = gain_at(&one_band(5, 12.0), CENTRES[7], RATE);

    assert!(gain.abs() < 1.0, "{gain} dB");
}

// nornheim: SOFT-57
#[test]
fn band_raised_leaves_a_tone_two_octaves_below_its_centre_within_1_db() {
    let gain = gain_at(&one_band(5, 12.0), CENTRES[3], RATE);

    assert!(gain.abs() < 1.0, "{gain} dB");
}

// nornheim: SOFT-57
#[test]
fn preamp_at_minus_6_db_lowers_a_tone_by_6_db() {
    let settings = Settings {
        preamp: -6.0,
        ..Settings::default()
    };

    let gain = gain_at(&settings, 440.0, RATE);

    assert!((gain + 6.0).abs() < 0.01, "{gain} dB");
}

// nornheim: SOFT-57
#[test]
fn second_channel_of_silence_stays_silent_whatever_the_first_holds() {
    let frames = 4800;
    let mut block = sine(1000.0, frames, RATE);
    block.extend(vec![0.0; frames]);

    Equalizer::new(RATE, 2, &one_band(5, 12.0)).process(&mut block, frames, 0..frames);

    assert!(block[frames..].iter().all(|sample| *sample == 0.0));
}

// nornheim: SOFT-57
#[test]
fn second_channel_is_filtered_as_the_first_is() {
    let frames = 4800;
    let tone = sine(1000.0, frames, RATE);
    let mut block = [tone.clone(), tone].concat();

    Equalizer::new(RATE, 2, &one_band(5, 12.0)).process(&mut block, frames, 0..frames);

    assert!(block[..frames] == block[frames..]);
}

// nornheim: SOFT-57
#[test]
fn band_at_16_khz_does_nothing_at_a_sample_rate_of_32_khz() {
    let input = sine(8000.0, 3200, 32_000);
    let mut output = input.clone();

    Equalizer::new(32_000, 1, &one_band(9, 12.0)).process(&mut output, 3200, 0..3200);

    assert!(output == input);
}

// nornheim: SOFT-57
#[test]
fn band_at_31_hz_raises_by_its_setting_at_every_usual_sample_rate() {
    let off: Vec<(u32, f64)> = [44_100, 48_000, 96_000, 192_000]
        .into_iter()
        .map(|rate| (rate, gain_at(&one_band(0, 12.0), CENTRES[0], rate)))
        .filter(|(_, gain)| (gain - 12.0).abs() >= 0.1)
        .collect();

    assert_eq!(off, []);
}

// nornheim: SOFT-57
#[test]
fn band_at_8_khz_raises_by_its_setting_at_every_usual_sample_rate() {
    let off: Vec<(u32, f64)> = [44_100, 48_000, 96_000, 192_000]
        .into_iter()
        .map(|rate| (rate, gain_at(&one_band(8, 12.0), CENTRES[8], rate)))
        .filter(|(_, gain)| (gain - 12.0).abs() >= 0.1)
        .collect();

    assert_eq!(off, []);
}

// nornheim: SOFT-57
#[test]
fn response_worked_out_from_the_filters_is_what_a_tone_measures() {
    let settings = Settings {
        preamp: -3.0,
        bands: [6.0, 0.0, -4.0, 0.0, 9.0, 0.0, 0.0, -12.0, 3.0, 0.0],
    };

    let worked_out = Equalizer::new(RATE, 1, &settings).response(700.0);

    let measured = gain_at(&settings, 700.0, RATE);
    assert!(
        (worked_out - measured).abs() < 0.05,
        "{worked_out} against {measured}"
    );
}

/// The lowest and the highest the response is from 31 Hz to 16 kHz, in
/// decibels, at 48 points an octave.
fn extremes(settings: &Settings) -> (f64, f64) {
    let equalizer = Equalizer::new(RATE, 1, settings);
    let octaves = (CENTRES[BANDS - 1] / CENTRES[0]).log2();
    let points = (octaves * 48.0) as usize;
    (0..=points)
        .map(|point| equalizer.response(CENTRES[0] * 2f64.powf(point as f64 / 48.0)))
        .fold((f64::MAX, f64::MIN), |(low, high), value| {
            (low.min(value), high.max(value))
        })
}

// nornheim: SOFT-57
#[test]
fn every_band_at_plus_6_db_raises_the_whole_range_by_between_6_and_10_db() {
    // Neighbouring bands overlap, so together they raise by more than
    // either is set to: the figures the README states.
    let (low, high) = extremes(&Settings {
        preamp: 0.0,
        bands: [6.0; BANDS],
    });

    // Measured: 6.6 to 9.3 dB.
    assert!(low > 6.0 && high < 10.0, "{low} to {high} dB");
}

// nornheim: SOFT-57
#[test]
fn lowest_band_raised_all_the_way_has_rung_out_within_the_tail() {
    let frames = RATE as usize;
    let tail = (TAIL_SECONDS * f64::from(RATE)) as usize;
    // A second of tone at the band's centre, then silence.
    let mut block = sine(CENTRES[0], frames, RATE);
    block.extend(vec![0.0; 2 * tail]);
    let total = block.len();

    Equalizer::new(RATE, 1, &one_band(0, 12.0)).process(&mut block, total, 0..total);

    let ringing = level(&block[frames + tail..]) - level(&block[frames / 2..frames]);
    assert!(ringing < -60.0, "{ringing} dB");
}

// How a setting is approached.

/// The level of a tone at a band's centre over the 5 ms that start
/// `milliseconds` after the band was set from 0 to +12 dB, less the level
/// it went in at.
fn gain_after(milliseconds: usize) -> f64 {
    let frames = RATE as usize / 2;
    let input = sine(CENTRES[5], frames, RATE);
    let mut output = input.clone();
    let mut equalizer = Equalizer::new(RATE, 1, &Settings::default());
    equalizer.set_band(5, 12.0);
    equalizer.process(&mut output, frames, 0..frames);
    let window = milliseconds * 48..(milliseconds + 5) * 48;
    level(&output[window.clone()]) - level(&input[window])
}

// The whole range of 24 dB is crossed in 50 ms, so 12 dB in 25 ms.

// nornheim: SOFT-58
#[test]
fn band_set_from_0_to_plus_12_db_is_about_half_way_after_12_milliseconds() {
    // Over the 5 ms from 10 ms on, the gain goes from 4.8 to 7.2 dB.
    let gain = gain_after(10);

    assert!((4.5..7.5).contains(&gain), "{gain} dB");
}

// nornheim: SOFT-58
#[test]
fn band_set_from_0_to_plus_12_db_has_arrived_after_50_milliseconds() {
    let gain = gain_after(50);

    assert!((gain - 12.0).abs() < 0.2, "{gain} dB");
}

// nornheim: SOFT-58
#[test]
fn equalizer_is_settled_50_milliseconds_after_a_band_was_set_across_the_whole_range() {
    let frames = RATE as usize / 20;
    let mut equalizer = Equalizer::new(RATE, 1, &one_band(5, -12.0));
    equalizer.set_band(5, 12.0);

    equalizer.process(&mut vec![0.0; frames], frames, 0..frames);

    assert!(equalizer.settled());
}

// nornheim: SOFT-58
#[test]
fn equalizer_is_not_settled_40_milliseconds_after_a_band_was_set_across_the_whole_range() {
    let frames = RATE as usize / 25;
    let mut equalizer = Equalizer::new(RATE, 1, &one_band(5, -12.0));
    equalizer.set_band(5, 12.0);

    equalizer.process(&mut vec![0.0; frames], frames, 0..frames);

    assert!(!equalizer.settled());
}

// nornheim: SOFT-58
#[test]
fn frames_before_a_setting_is_changed_are_those_of_the_setting_before() {
    let frames = 4800;
    let input = sine(CENTRES[5], frames, RATE);
    let mut unchanged = input.clone();
    Equalizer::new(RATE, 1, &one_band(5, 6.0)).process(&mut unchanged, frames, 0..frames);

    let mut changed = input;
    let mut equalizer = Equalizer::new(RATE, 1, &one_band(5, 6.0));
    equalizer.process(&mut changed, frames, 0..2000);
    equalizer.set_band(5, -6.0);
    equalizer.process(&mut changed, frames, 2000..frames);

    assert!(changed[..2000] == unchanged[..2000]);
}

// nornheim: SOFT-58
#[test]
fn tone_steps_no_further_across_a_change_of_the_preamp_than_it_does_before_it() {
    let frames = 9600;
    let mut block = sine(1000.0, frames, RATE);
    let before = largest_step(&block);
    let mut equalizer = Equalizer::new(RATE, 1, &Settings::default());
    equalizer.process(&mut block, frames, 0..1000);
    equalizer.set_preamp(-12.0);

    equalizer.process(&mut block, frames, 1000..frames);

    assert!(largest_step(&block) <= before * 1.001);
}

// nornheim: SOFT-58
#[test]
fn tone_steps_no_further_across_a_change_of_a_band_than_it_does_at_the_louder_setting() {
    let frames = 9600;
    let tone = sine(CENTRES[5], frames, RATE);
    let mut raised = tone.clone();
    Equalizer::new(RATE, 1, &one_band(5, 12.0)).process(&mut raised, frames, 0..frames);
    let at_the_louder = largest_step(&raised[frames / 2..]);

    let mut block = tone;
    let mut equalizer = Equalizer::new(RATE, 1, &Settings::default());
    equalizer.process(&mut block, frames, 0..1000);
    equalizer.set_band(5, 12.0);
    equalizer.process(&mut block, frames, 1000..frames);

    assert!(largest_step(&block) <= at_the_louder * 1.01);
}

// nornheim: SOFT-58
#[test]
fn band_that_has_come_back_to_0_db_leaves_the_audio_as_it_is() {
    let frames = 9600;
    let input = sine(CENTRES[5], frames, RATE);
    let mut output = input.clone();
    let mut equalizer = Equalizer::new(RATE, 1, &one_band(5, 12.0));
    equalizer.set_band(5, 0.0);

    equalizer.process(&mut output, frames, 0..frames);

    // The band is at 0 after 25 ms, which is 1200 frames.
    assert!(output[2400..] == input[2400..]);
}

// nornheim: SOFT-58
#[test]
fn settings_given_at_the_start_hold_from_the_first_sample() {
    assert!(Equalizer::new(RATE, 1, &one_band(5, 12.0)).settled());
}

// nornheim: SOFT-58
#[test]
fn block_processed_in_pieces_is_the_block_processed_whole() {
    let frames = 4800;
    let input = sine(CENTRES[5], frames, RATE);
    let start = |equalizer: &mut Equalizer| equalizer.set_band(5, 12.0);
    let mut whole = input.clone();
    let mut equalizer = Equalizer::new(RATE, 1, &Settings::default());
    start(&mut equalizer);
    equalizer.process(&mut whole, frames, 0..frames);

    let mut pieces = input;
    let mut equalizer = Equalizer::new(RATE, 1, &Settings::default());
    start(&mut equalizer);
    let mut from = 0;
    for length in [1, 7, 16, 33, 500, 1000, 3243] {
        equalizer.process(&mut pieces, frames, from..from + length);
        from += length;
    }

    assert!(pieces == whole);
}

// nornheim: SOFT-58
#[test]
fn equalizer_after_a_reset_gives_what_a_new_one_gives() {
    let frames = 4800;
    let input = sine(CENTRES[5], frames, RATE);
    let mut fresh = input.clone();
    Equalizer::new(RATE, 1, &one_band(5, 12.0)).process(&mut fresh, frames, 0..frames);

    let mut equalizer = Equalizer::new(RATE, 1, &one_band(5, 12.0));
    equalizer.process(&mut input.clone(), frames, 0..frames);
    equalizer.reset();
    let mut after_reset = input;
    equalizer.process(&mut after_reset, frames, 0..frames);

    assert!(after_reset == fresh);
}

// nornheim: SOFT-58
#[test]
fn reset_takes_a_setting_to_where_it_was_heading() {
    let mut equalizer = Equalizer::new(RATE, 1, &Settings::default());
    equalizer.set_band(5, 12.0);

    equalizer.reset();

    assert!((equalizer.response(CENTRES[5]) - 12.0).abs() < 0.01);
}
