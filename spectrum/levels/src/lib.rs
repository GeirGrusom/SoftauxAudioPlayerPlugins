//! From the magnitude spectrum a visualizer is given each frame to what a
//! spectrum analyser draws: levels by pitch that rise at once and fall
//! steadily.
//!
//! This is the arithmetic of the Softaux spectrum analyser plugin, kept
//! apart from the plugin so that it builds and is tested natively. It has
//! no dependencies and uses no `unsafe`.

/// How many points the range of pitch is divided into.
pub const POINTS: usize = 64;

/// How many bars are drawn: each is the louder of two neighbouring points.
pub const BARS: usize = POINTS / 2;

/// The frequency the first point starts at.
pub const LOWEST_HZ: f32 = 20.0;

/// The frequency the last point ends at, unless half the sample rate is
/// lower.
pub const HIGHEST_HZ: f32 = 20_000.0;

/// The range of loudness shown, in decibels below full scale.
pub const RANGE_DB: f32 = 72.0;

/// How long a level takes to fall through the whole range.
pub const FALL_SECONDS: f32 = 0.6;

/// The frequency at which `point` starts, for audio at `sample_rate`. Point
/// [`POINTS`] is where the last point ends. The points are equal steps of
/// pitch.
pub fn point_edge(point: usize, sample_rate: u32) -> f32 {
    let highest = HIGHEST_HZ.min(sample_rate as f32 / 2.0);
    LOWEST_HZ * (highest / LOWEST_HZ).powf(point as f32 / POINTS as f32)
}

/// The magnitude at each point: the largest of the spectrum's values whose
/// frequency falls in the point's step of pitch. A step that holds none of
/// them, as the narrow ones at the low end do, takes its value from between
/// the two values either side of its centre.
///
/// `spectrum` holds the magnitudes from 0 Hz to half of `sample_rate` at
/// equal steps of frequency, both ends included.
pub fn magnitudes(spectrum: &[f32], sample_rate: u32) -> [f32; POINTS] {
    let mut points = [0.0; POINTS];
    if spectrum.len() < 2 || sample_rate == 0 {
        return points;
    }
    let last = spectrum.len() - 1;
    // The step of frequency from one value of the spectrum to the next.
    let step = sample_rate as f32 / 2.0 / last as f32;
    for (point, value) in points.iter_mut().enumerate() {
        let low = point_edge(point, sample_rate);
        let high = point_edge(point + 1, sample_rate);
        let first = (low / step).ceil() as usize;
        let end = ((high / step).ceil() as usize).min(last + 1);
        *value = if first < end {
            spectrum[first..end].iter().copied().fold(0.0, f32::max)
        } else {
            let centre = ((low * high).sqrt() / step).min(last as f32);
            let below = centre.floor() as usize;
            let above = (below + 1).min(last);
            let between = centre - below as f32;
            spectrum[below] + (spectrum[above] - spectrum[below]) * between
        };
    }
    points
}

/// How loud a magnitude is, from 0 to 1 over [`RANGE_DB`]: full scale is 1,
/// and the bottom of the range and anything quieter is 0.
pub fn level(magnitude: f32) -> f32 {
    if magnitude <= 0.0 || !magnitude.is_finite() {
        return 0.0;
    }
    (1.0 + 20.0 * magnitude.log10() / RANGE_DB).clamp(0.0, 1.0)
}

/// The levels an analyser shows, from one frame to the next.
#[derive(Debug, Clone, PartialEq)]
pub struct Levels {
    values: [f32; POINTS],
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            values: [0.0; POINTS],
        }
    }
}

impl Levels {
    /// Takes in the spectrum of a frame that comes `seconds` after the one
    /// before. A level goes up to a louder value at once. Otherwise it falls
    /// at the rate of the whole range in [`FALL_SECONDS`], and no further
    /// than the frame's own value.
    pub fn update(&mut self, spectrum: &[f32], sample_rate: u32, seconds: f32) {
        // A time that is no time between frames changes nothing by itself.
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        let fall = seconds / FALL_SECONDS;
        let magnitudes = magnitudes(spectrum, sample_rate);
        for (value, magnitude) in self.values.iter_mut().zip(magnitudes) {
            *value = level(magnitude).max(*value - fall).max(0.0);
        }
    }

    /// The level at each point of pitch, from the lowest up.
    pub fn points(&self) -> &[f32; POINTS] {
        &self.values
    }

    /// The level of each bar: the louder of its two points.
    pub fn bars(&self) -> [f32; BARS] {
        let mut bars = [0.0; BARS];
        for (bar, [first, second]) in bars.iter_mut().zip(self.values.as_chunks().0) {
            *bar = first.max(*second);
        }
        bars
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    /// The spectrum of a window of 2048 samples: 1025 values, 23.4 Hz apart.
    const VALUES: usize = 1025;

    /// A spectrum that is `magnitude` at the value nearest `frequency` and
    /// nothing elsewhere.
    fn tone(frequency: f32, magnitude: f32) -> Vec<f32> {
        let mut spectrum = vec![0.0; VALUES];
        let step = RATE as f32 / 2.0 / (VALUES - 1) as f32;
        spectrum[(frequency / step).round() as usize] = magnitude;
        spectrum
    }

    /// The point whose step of pitch holds `frequency`.
    fn point_of(frequency: f32) -> usize {
        (0..POINTS)
            .find(|&point| frequency < point_edge(point + 1, RATE))
            .unwrap()
    }

    /// The points that are not zero.
    fn sounding(points: &[f32; POINTS]) -> Vec<usize> {
        (0..POINTS).filter(|&point| points[point] > 0.0).collect()
    }

    // nornheim: SOFT-52
    #[test]
    fn first_point_starts_at_20_hz() {
        assert_eq!(point_edge(0, RATE), 20.0);
    }

    // nornheim: SOFT-52
    #[test]
    fn last_point_ends_at_20_khz() {
        assert!((point_edge(POINTS, RATE) - 20_000.0).abs() < 0.5);
    }

    // nornheim: SOFT-52
    #[test]
    fn last_point_ends_at_half_the_sample_rate_when_that_is_below_20_khz() {
        assert!((point_edge(POINTS, 22_050) - 11_025.0).abs() < 0.5);
    }

    // nornheim: SOFT-52
    #[test]
    fn points_are_equal_steps_of_pitch() {
        let ratios: Vec<f32> = (0..POINTS)
            .map(|point| point_edge(point + 1, RATE) / point_edge(point, RATE))
            .collect();

        let widest = ratios.iter().copied().fold(f32::MIN, f32::max);
        let narrowest = ratios.iter().copied().fold(f32::MAX, f32::min);
        assert!(widest - narrowest < 1e-4, "{narrowest} to {widest}");
    }

    // nornheim: SOFT-52
    #[test]
    fn tone_in_the_middle_of_the_range_sounds_at_the_point_of_its_pitch_alone() {
        let points = magnitudes(&tone(1000.0, 0.5), RATE);

        assert_eq!(sounding(&points), [point_of(1000.0)]);
    }

    // nornheim: SOFT-52
    #[test]
    fn tone_high_in_the_range_sounds_at_the_point_of_its_pitch_alone() {
        let points = magnitudes(&tone(15_000.0, 0.5), RATE);

        assert_eq!(sounding(&points), [point_of(15_000.0)]);
    }

    // nornheim: SOFT-52
    #[test]
    fn point_takes_the_largest_of_the_values_in_its_step() {
        // Two values in the step of the point at 10 kHz, which is about a
        // kilohertz wide.
        let mut spectrum = tone(10_000.0, 0.2);
        let louder = tone(10_300.0, 0.7);
        for (value, other) in spectrum.iter_mut().zip(louder) {
            *value = value.max(other);
        }

        assert_eq!(magnitudes(&spectrum, RATE)[point_of(10_000.0)], 0.7);
    }

    // nornheim: SOFT-52
    #[test]
    fn point_at_the_low_end_with_no_value_in_its_step_reads_between_its_neighbours() {
        // The first point is 20 to 22.3 Hz. The spectrum's values are at 0
        // and 23.4 Hz; the point's centre, 21.1 Hz, is 0.9 of the way.
        let mut spectrum = vec![0.0; VALUES];
        spectrum[1] = 1.0;

        let value = magnitudes(&spectrum, RATE)[0];

        assert!((value - 0.9).abs() < 0.01, "{value}");
    }

    // nornheim: SOFT-52
    #[test]
    fn spectrum_of_no_values_gives_points_of_nothing() {
        assert_eq!(magnitudes(&[], RATE), [0.0; POINTS]);
    }

    // nornheim: SOFT-52
    #[test]
    fn magnitude_at_full_scale_is_a_level_of_one() {
        assert_eq!(level(1.0), 1.0);
    }

    // nornheim: SOFT-52
    #[test]
    fn magnitude_36_db_below_full_scale_is_a_level_of_a_half() {
        let magnitude = 10f32.powf(-36.0 / 20.0);

        assert!((level(magnitude) - 0.5).abs() < 1e-5);
    }

    // nornheim: SOFT-52
    #[test]
    fn magnitude_72_db_below_full_scale_is_a_level_of_nothing() {
        let magnitude = 10f32.powf(-72.0 / 20.0);

        assert!(level(magnitude) < 1e-5);
    }

    // nornheim: SOFT-52
    #[test]
    fn magnitude_below_the_range_is_a_level_of_nothing() {
        assert_eq!(level(1e-6), 0.0);
    }

    // nornheim: SOFT-52
    #[test]
    fn magnitude_above_full_scale_is_a_level_of_one() {
        assert_eq!(level(4.0), 1.0);
    }

    // nornheim: SOFT-52
    #[test]
    fn magnitude_of_nothing_is_a_level_of_nothing() {
        assert_eq!(level(0.0), 0.0);
    }

    // nornheim: SOFT-52
    #[test]
    fn level_rises_to_a_louder_value_in_one_frame() {
        let mut levels = Levels::default();

        levels.update(&tone(1000.0, 1.0), RATE, 1.0 / 60.0);

        assert_eq!(levels.points()[point_of(1000.0)], 1.0);
    }

    // nornheim: SOFT-52
    #[test]
    fn level_no_longer_fed_falls_by_a_quarter_of_the_range_in_150_milliseconds() {
        let mut levels = Levels::default();
        levels.update(&tone(1000.0, 1.0), RATE, 0.0);

        levels.update(&vec![0.0; VALUES], RATE, 0.15);

        assert!((levels.points()[point_of(1000.0)] - 0.75).abs() < 1e-5);
    }

    // nornheim: SOFT-52
    #[test]
    fn level_falls_as_far_in_many_short_frames_as_in_one_long_one() {
        let silence = vec![0.0; VALUES];
        let mut levels = Levels::default();
        levels.update(&tone(1000.0, 1.0), RATE, 0.0);

        for _ in 0..30 {
            levels.update(&silence, RATE, 0.005);
        }

        assert!((levels.points()[point_of(1000.0)] - 0.75).abs() < 1e-4);
    }

    // nornheim: SOFT-52
    #[test]
    fn level_falls_no_further_than_the_value_of_the_frame() {
        let mut levels = Levels::default();
        levels.update(&tone(1000.0, 1.0), RATE, 0.0);
        let quieter = 10f32.powf(-18.0 / 20.0);

        levels.update(&tone(1000.0, quieter), RATE, 10.0);

        assert!((levels.points()[point_of(1000.0)] - 0.75).abs() < 1e-5);
    }

    // nornheim: SOFT-52
    #[test]
    fn level_left_for_longer_than_the_fall_takes_is_nothing() {
        let mut levels = Levels::default();
        levels.update(&tone(1000.0, 1.0), RATE, 0.0);

        levels.update(&vec![0.0; VALUES], RATE, 5.0);

        assert_eq!(levels.points(), &[0.0; POINTS]);
    }

    // nornheim: SOFT-52
    #[test]
    fn bar_is_the_louder_of_its_two_points() {
        let mut levels = Levels::default();
        // One point of the pair that makes a bar is fed, the other is not.
        let point = point_of(1000.0);
        levels.update(&tone(1000.0, 1.0), RATE, 0.0);

        assert_eq!(levels.bars()[point / 2], 1.0);
    }
}
