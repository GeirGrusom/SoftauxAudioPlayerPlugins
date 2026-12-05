//! From the sound a visualizer is given each frame to the few values a
//! scene moves by: how loud the bass, the middle and the treble are, how
//! loud it is as a whole, and a pulse on each beat.
//!
//! Every value rises fast and falls steadily, which is what makes a scene
//! move fluidly and not nervously. A scene draws from these and never from
//! the spectrum itself.
//!
//! This is arithmetic of the Softaux scene visualizer plugin, kept apart
//! from the plugin so that it builds and is tested natively. It has no
//! dependencies and uses no `unsafe`.

/// The range of loudness the values cover, in decibels below a sine at full
/// scale. Quieter than that is 0.
pub const RANGE_DB: f32 = 48.0;

/// How long a value takes to come most of the way (all but 1/e) up to
/// something louder.
pub const RISE_SECONDS: f32 = 0.03;

/// How long a value takes to fall from 1 to 0 when the sound has gone.
pub const FALL_SECONDS: f32 = 0.5;

/// How long the pulse of a beat takes to fall from 1 to 0.
pub const BEAT_SECONDS: f32 = 0.4;

/// The time the bass is averaged over to tell what it "has been".
pub const USUAL_SECONDS: f32 = 1.0;

/// How far the bass must be above what it has been, and above what it was
/// the frame before, to be a beat. A beat is the bass jumping up: a bass
/// that stays loud is one beat, where it began.
pub const BEAT_RISE: f32 = 0.15;

/// The shortest time from one beat to the next.
pub const BEAT_APART_SECONDS: f32 = 0.2;

/// The longest time one frame is taken to be. A frame that comes later
/// than this, after the window was hidden for instance, moves the values
/// no further than this.
pub const LONGEST_FRAME_SECONDS: f32 = 0.1;

/// What a scene moves by. Every value is from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Motion {
    /// How loud the lowest third of the range of pitch is.
    pub bass: f32,
    /// How loud the middle third is.
    pub middle: f32,
    /// How loud the highest third is.
    pub treble: f32,
    /// How loud the sound is as a whole.
    pub level: f32,
    /// 1 at a beat, falling to 0 after it.
    pub beat: f32,
}

/// How loud a magnitude is, from 0 to 1 over [`RANGE_DB`]. `full` is the
/// magnitude that counts as 1.
fn loudness(magnitude: f32, full: f32) -> f32 {
    if magnitude <= 0.0 || !magnitude.is_finite() {
        return 0.0;
    }
    (1.0 + 20.0 * (magnitude / full).log10() / RANGE_DB).clamp(0.0, 1.0)
}

/// How loud each third of the bands is: bass, middle, treble. The bands
/// are equal steps of pitch from low to high, each the magnitude of the
/// loudest part of the spectrum in it, where a sine at full scale is a
/// half. A third is as loud as its loudest band.
pub fn thirds(bands: &[f32]) -> [f32; 3] {
    let third = bands.len() / 3;
    let loudest = |bands: &[f32]| loudness(bands.iter().copied().fold(0.0, f32::max), 0.5);
    [
        loudest(&bands[..third]),
        loudest(&bands[third..bands.len() - third]),
        loudest(&bands[bands.len() - third..]),
    ]
}

/// How loud the sound is as a whole, from the RMS level of each channel,
/// where a sine at full scale has that of the square root of a half.
pub fn overall(rms: &[f32]) -> f32 {
    if rms.is_empty() {
        return 0.0;
    }
    let mean = rms.iter().sum::<f32>() / rms.len() as f32;
    loudness(mean, std::f32::consts::FRAC_1_SQRT_2)
}

/// A value one frame on: most of the way up to `towards` when that is
/// above it, and otherwise down by the frame's share of [`FALL_SECONDS`],
/// no further than `towards`.
pub fn follow(value: f32, towards: f32, seconds: f32) -> f32 {
    if towards > value {
        value + (towards - value) * (1.0 - (-seconds / RISE_SECONDS).exp())
    } else {
        (value - seconds / FALL_SECONDS).max(towards)
    }
}

/// Follows the sound from frame to frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Follower {
    motion: Motion,
    /// What the bass has been over the last [`USUAL_SECONDS`].
    usual_bass: f32,
    /// The bass of the frame before, as it was and not as it is followed.
    last_bass: f32,
    /// The time since the last beat.
    since_beat: f32,
}

impl Default for Follower {
    fn default() -> Self {
        Self::new()
    }
}

impl Follower {
    /// A follower that has heard nothing: every value is 0.
    pub fn new() -> Self {
        Self {
            motion: Motion::default(),
            usual_bass: 0.0,
            last_bass: 0.0,
            since_beat: BEAT_APART_SECONDS,
        }
    }

    /// The values as they are.
    pub fn motion(&self) -> Motion {
        self.motion
    }

    /// Takes in the sound of one frame, `seconds` after the frame before,
    /// and gives the values a scene draws that frame from.
    pub fn advance(&mut self, bands: &[f32], rms: &[f32], seconds: f32) -> Motion {
        let seconds = if seconds.is_finite() {
            seconds.clamp(0.0, LONGEST_FRAME_SECONDS)
        } else {
            0.0
        };
        let [bass, middle, treble] = thirds(bands);
        self.since_beat += seconds;
        let beat = bass > self.usual_bass + BEAT_RISE
            && bass > self.last_bass + BEAT_RISE
            && self.since_beat >= BEAT_APART_SECONDS;
        self.last_bass = bass;
        if beat {
            self.since_beat = 0.0;
        }
        self.usual_bass += (bass - self.usual_bass) * (1.0 - (-seconds / USUAL_SECONDS).exp());
        let was = self.motion;
        self.motion = Motion {
            bass: follow(was.bass, bass, seconds),
            middle: follow(was.middle, middle, seconds),
            treble: follow(was.treble, treble, seconds),
            level: follow(was.level, overall(rms), seconds),
            beat: if beat {
                1.0
            } else {
                (was.beat - seconds / BEAT_SECONDS).max(0.0)
            },
        };
        self.motion
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The time from one frame to the next at sixty frames a second.
    const FRAME: f32 = 1.0 / 60.0;

    /// The bands the player gives: 32 of them.
    const BANDS: usize = 32;

    /// Bands that are silent but for one, which holds a sine at full scale.
    fn sine_in(band: usize) -> [f32; BANDS] {
        let mut bands = [0.0; BANDS];
        bands[band] = 0.5;
        bands
    }

    const SILENCE: [f32; BANDS] = [0.0; BANDS];

    /// The RMS levels of a sine at full scale in both channels.
    const FULL: [f32; 2] = [std::f32::consts::FRAC_1_SQRT_2; 2];

    /// A follower that has been given the same sound for `seconds`.
    fn after(bands: &[f32], rms: &[f32], seconds: f32) -> Follower {
        let mut follower = Follower::new();
        for _ in 0..(seconds / FRAME).round() as usize {
            follower.advance(bands, rms, FRAME);
        }
        follower
    }

    // nornheim: SOFT-91/AC1
    #[test]
    fn sine_at_full_scale_in_the_lowest_band_is_all_bass() {
        assert_eq!(thirds(&sine_in(0)), [1.0, 0.0, 0.0]);
    }

    // nornheim: SOFT-91/AC1
    #[test]
    fn sine_at_full_scale_in_the_middle_band_is_all_middle() {
        assert_eq!(thirds(&sine_in(BANDS / 2)), [0.0, 1.0, 0.0]);
    }

    // nornheim: SOFT-91/AC1
    #[test]
    fn sine_at_full_scale_in_the_highest_band_is_all_treble() {
        assert_eq!(thirds(&sine_in(BANDS - 1)), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn third_is_as_loud_as_its_loudest_band() {
        let mut bands = sine_in(1);
        bands[2] = 0.05;

        assert_eq!(thirds(&bands)[0], 1.0);
    }

    #[test]
    fn sine_half_the_range_below_full_scale_is_a_bass_of_a_half() {
        let mut bands = SILENCE;
        bands[0] = 0.5 * 10f32.powf(-RANGE_DB / 2.0 / 20.0);

        assert!((thirds(&bands)[0] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn sound_below_the_range_is_a_bass_of_zero() {
        let mut bands = SILENCE;
        bands[0] = 0.5 * 10f32.powf(-(RANGE_DB + 6.0) / 20.0);

        assert_eq!(thirds(&bands)[0], 0.0);
    }

    #[test]
    fn band_that_is_not_a_number_is_taken_as_silent() {
        let mut bands = SILENCE;
        bands[0] = f32::NAN;

        assert_eq!(thirds(&bands), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn no_bands_at_all_are_silence() {
        assert_eq!(thirds(&[]), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn sine_at_full_scale_in_every_channel_is_a_level_of_one() {
        assert_eq!(overall(&FULL), 1.0);
    }

    #[test]
    fn sound_in_one_channel_of_two_is_quieter_than_in_both() {
        let one = overall(&[FULL[0], 0.0]);

        assert!(0.0 < one && one < overall(&FULL), "{one}");
    }

    #[test]
    fn no_channels_at_all_are_a_level_of_zero() {
        assert_eq!(overall(&[]), 0.0);
    }

    // nornheim: SOFT-91/AC2
    #[test]
    fn value_rises_further_in_a_frame_than_it_falls_in_one() {
        let risen = follow(0.0, 1.0, FRAME);
        let fallen = 1.0 - follow(1.0, 0.0, FRAME);

        assert!(risen > 5.0 * fallen, "risen {risen}, fallen {fallen}");
    }

    // nornheim: SOFT-91/AC2
    #[test]
    fn value_falls_from_one_to_zero_in_the_time_set_for_it() {
        let halfway = follow(1.0, 0.0, FALL_SECONDS / 2.0);

        assert!((halfway - 0.5).abs() < 1e-6, "{halfway}");
    }

    #[test]
    fn value_falls_no_further_than_the_sound_it_follows() {
        assert_eq!(follow(1.0, 0.75, FALL_SECONDS), 0.75);
    }

    #[test]
    fn value_is_nearly_up_to_a_steady_sound_after_a_tenth_of_a_second() {
        let follower = after(&sine_in(0), &FULL, 0.1);

        assert!(follower.motion().bass > 0.95, "{:?}", follower.motion());
    }

    // nornheim: SOFT-91/AC3
    #[test]
    fn bass_that_jumps_up_is_a_beat_of_one() {
        let mut follower = after(&SILENCE, &[0.0, 0.0], 1.0);

        let motion = follower.advance(&sine_in(0), &FULL, FRAME);

        assert_eq!(motion.beat, 1.0);
    }

    // nornheim: SOFT-91/AC3
    #[test]
    fn beat_has_fallen_below_a_half_within_half_a_second_of_a_bass_that_stays() {
        let mut follower = after(&SILENCE, &[0.0, 0.0], 1.0);
        follower.advance(&sine_in(0), &FULL, FRAME);

        for _ in 0..30 {
            follower.advance(&sine_in(0), &FULL, FRAME);
        }

        assert!(follower.motion().beat < 0.5, "{:?}", follower.motion());
    }

    // nornheim: SOFT-91/AC3
    #[test]
    fn bass_that_jumps_up_and_stays_is_one_beat() {
        let mut follower = after(&SILENCE, &[0.0, 0.0], 1.0);

        let beats = (0..120)
            .filter(|_| follower.advance(&sine_in(0), &FULL, FRAME).beat == 1.0)
            .count();

        assert_eq!(beats, 1);
    }

    #[test]
    fn bass_drum_twice_a_second_is_a_beat_each_time() {
        let mut follower = after(&SILENCE, &[0.0, 0.0], 1.0);

        // Four drums: loud for three frames in every thirty.
        let beats = (0..120)
            .filter(|frame| {
                let bands = if frame % 30 < 3 { sine_in(0) } else { SILENCE };
                follower.advance(&bands, &FULL, FRAME).beat == 1.0
            })
            .count();

        assert_eq!(beats, 4);
    }

    #[test]
    fn treble_that_jumps_up_leaves_the_beat_at_zero() {
        let mut follower = after(&SILENCE, &[0.0, 0.0], 1.0);

        let motion = follower.advance(&sine_in(BANDS - 1), &FULL, FRAME);

        assert_eq!(motion.beat, 0.0);
    }

    // nornheim: SOFT-91/AC4
    #[test]
    fn second_of_silence_after_sound_brings_every_value_to_zero() {
        let mut follower = after(&[0.5; BANDS], &FULL, 1.0);

        for _ in 0..60 {
            follower.advance(&SILENCE, &[0.0, 0.0], FRAME);
        }

        assert_eq!(follower.motion(), Motion::default());
    }

    #[test]
    fn frame_that_comes_late_moves_the_values_as_the_longest_frame_does() {
        let mut late = after(&[0.5; BANDS], &FULL, 1.0);
        let mut longest = late.clone();

        late.advance(&SILENCE, &[0.0, 0.0], 30.0);
        longest.advance(&SILENCE, &[0.0, 0.0], LONGEST_FRAME_SECONDS);

        assert_eq!(late.motion(), longest.motion());
    }

    #[test]
    fn frame_whose_time_is_not_a_number_leaves_the_values_as_they_were() {
        let mut follower = after(&[0.5; BANDS], &FULL, 1.0);
        let before = follower.motion();

        follower.advance(&[0.5; BANDS], &FULL, f32::NAN);

        assert_eq!(follower.motion(), before);
    }
}
