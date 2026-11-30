//! The filters of a graphic equalizer: ten peaking bands an octave apart and
//! a pre-amplifier.
//!
//! This is the arithmetic of the Softaux equalizer plugin, kept apart from
//! the plugin so that it builds and is tested natively. It has no
//! dependencies and uses no `unsafe`, and once an [`Equalizer`] has been made
//! it allocates nothing.
//!
//! Each band is the peaking filter of the Audio EQ Cookbook: a second-order
//! section that raises or lowers by the band's setting at its centre and
//! leaves what is far from it alone. The ten are in series, each channel
//! filtered on its own. A band at 0 dB is left out, so an equalizer with
//! everything at 0 gives back exactly what it was given.
//!
//! A setting is not jumped to, which would click, but approached at a fixed
//! rate: see [`RAMP_DB_PER_SECOND`].

use std::f64::consts::PI;
use std::ops::Range;

/// How many bands there are.
pub const BANDS: usize = 10;

/// The centre of each band, in hertz: an octave apart, from 31 Hz to 16 kHz.
pub const CENTRES: [f64; BANDS] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16_000.0,
];

/// How far a band or the pre-amplifier can be set either way, in decibels.
pub const RANGE_DB: f32 = 12.0;

/// The width of a band, in octaves.
pub const WIDTH_OCTAVES: f64 = 1.0;

/// How fast a setting is approached: the whole range, 24 dB, in 50 ms.
pub const RAMP_DB_PER_SECOND: f64 = 480.0;

/// How long the equalizer rings on after its input stops, at the most: the
/// lowest band raised all the way is the slowest to die away.
pub const TAIL_SECONDS: f64 = 0.25;

/// A band whose centre is not below this part of the sample rate cannot be
/// made as designed so near the top of what the rate carries, and does
/// nothing.
const HIGHEST_CENTRE: f64 = 0.45;

/// How many frames a band's gain moves before its filter is worked out
/// again.
const UPDATE_FRAMES: usize = 16;

/// What the listener sets, in decibels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Settings {
    pub preamp: f32,
    pub bands: [f32; BANDS],
}

/// A second-order section, with the coefficient of the newest output taken
/// as one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Section {
    b: [f64; 3],
    a: [f64; 2],
}

impl Section {
    /// The peaking filter at `centre` hertz that raises by `gain` decibels
    /// there, for audio at `sample_rate`.
    fn peaking(centre: f64, gain: f64, sample_rate: f64) -> Self {
        let amplitude = 10f64.powf(gain / 40.0);
        let angle = 2.0 * PI * centre / sample_rate;
        // The cookbook's form for a width in octaves. The factor of the
        // angle over its sine keeps a band near the top of what the sample
        // rate carries as wide as the others, where the filter's scale of
        // frequency is squeezed.
        let alpha = angle.sin()
            * (std::f64::consts::LN_2 / 2.0 * WIDTH_OCTAVES * angle / angle.sin()).sinh();
        let cosine = angle.cos();
        let a0 = 1.0 + alpha / amplitude;
        Self {
            b: [
                (1.0 + alpha * amplitude) / a0,
                -2.0 * cosine / a0,
                (1.0 - alpha * amplitude) / a0,
            ],
            a: [-2.0 * cosine / a0, (1.0 - alpha / amplitude) / a0],
        }
    }

    /// How much the section raises a tone of `frequency` hertz, in decibels.
    fn response(&self, frequency: f64, sample_rate: f64) -> f64 {
        let angle = 2.0 * PI * frequency / sample_rate;
        // The size of a polynomial in the unit delay, at this frequency.
        let size = |c0: f64, c1: f64, c2: f64| {
            let real = c0 + c1 * angle.cos() + c2 * (2.0 * angle).cos();
            let imaginary = -c1 * angle.sin() - c2 * (2.0 * angle).sin();
            real.hypot(imaginary)
        };
        20.0 * (size(self.b[0], self.b[1], self.b[2]) / size(1.0, self.a[0], self.a[1])).log10()
    }
}

/// One band: where its gain is, where it is heading, and its filter.
#[derive(Debug, Clone, Copy)]
struct Band {
    /// The gain now and the gain set, in decibels.
    gain: f64,
    target: f64,
    section: Section,
    /// False for a band too near the top of the sample rate to be made.
    possible: bool,
}

impl Band {
    /// Whether the band is in the series: not at rest at 0 dB.
    fn active(&self) -> bool {
        self.possible && (self.gain != 0.0 || self.target != 0.0)
    }
}

/// A value on its way to another at a fixed rate. Returns it moved by at
/// most `step`, landing on the target exactly.
fn approach(value: f64, target: f64, step: f64) -> f64 {
    if (target - value).abs() <= step {
        target
    } else if target > value {
        value + step
    } else {
        value - step
    }
}

fn amplitude_of(decibels: f64) -> f64 {
    10f64.powf(decibels / 20.0)
}

/// A ten-band graphic equalizer for audio of one sample rate and channel
/// count.
#[derive(Debug, Clone)]
pub struct Equalizer {
    sample_rate: f64,
    channels: usize,
    bands: [Band; BANDS],
    /// The pre-amplifier's gain now and the gain set, in decibels.
    preamp: f64,
    preamp_target: f64,
    /// The filters' memory: for each channel, two values a band.
    memory: Vec<[[f64; 2]; BANDS]>,
    /// The pre-amplifier's amplitude at the start and at the end of the
    /// stretch of frames being processed, through which it moves evenly.
    amplitude: (f64, f64),
    /// Frames left of that stretch, at the end of which gains that are
    /// moving are moved again. It runs on from one call to the next, so
    /// that the audio is the same however it is cut into blocks.
    until_update: usize,
}

impl Equalizer {
    /// An equalizer with these settings, which hold from the first sample.
    pub fn new(sample_rate: u32, channels: usize, settings: &Settings) -> Self {
        let rate = f64::from(sample_rate);
        let bands = std::array::from_fn(|band| {
            let gain = f64::from(settings.bands[band].clamp(-RANGE_DB, RANGE_DB));
            Band {
                gain,
                target: gain,
                section: Section::peaking(CENTRES[band], gain, rate),
                possible: CENTRES[band] < HIGHEST_CENTRE * rate,
            }
        });
        let preamp = f64::from(settings.preamp.clamp(-RANGE_DB, RANGE_DB));
        Self {
            sample_rate: rate,
            channels,
            bands,
            preamp,
            preamp_target: preamp,
            memory: vec![[[0.0; 2]; BANDS]; channels],
            amplitude: (amplitude_of(preamp), amplitude_of(preamp)),
            until_update: 0,
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Sets the pre-amplifier, in decibels. It is approached from the next
    /// frame processed.
    pub fn set_preamp(&mut self, decibels: f32) {
        self.end_stretch();
        self.preamp_target = f64::from(decibels.clamp(-RANGE_DB, RANGE_DB));
    }

    /// Sets a band, in decibels. It is approached from the next frame
    /// processed. A band the equalizer does not have is not set.
    pub fn set_band(&mut self, band: usize, decibels: f32) {
        if band < BANDS {
            self.end_stretch();
            self.bands[band].target = f64::from(decibels.clamp(-RANGE_DB, RANGE_DB));
        }
    }

    /// Ends the stretch being processed where it stands, so that a setting
    /// just made is approached from the next frame. The pre-amplifier, which
    /// moves through a stretch, stays where it has got to.
    fn end_stretch(&mut self) {
        if self.until_update > 0 {
            let along = (UPDATE_FRAMES - self.until_update) as f64 / UPDATE_FRAMES as f64;
            let reached = self.amplitude.0 + (self.amplitude.1 - self.amplitude.0) * along;
            self.preamp = 20.0 * reached.log10();
            self.until_update = 0;
        }
    }

    /// Whether every setting has been reached.
    pub fn settled(&self) -> bool {
        self.preamp == self.preamp_target && self.bands.iter().all(|band| band.gain == band.target)
    }

    /// Clears the filters' memory and takes every setting to where it was
    /// heading. Allocates nothing.
    pub fn reset(&mut self) {
        self.memory.fill([[0.0; 2]; BANDS]);
        for (index, band) in self.bands.iter_mut().enumerate() {
            band.gain = band.target;
            band.section = Section::peaking(CENTRES[index], band.gain, self.sample_rate);
        }
        self.preamp = self.preamp_target;
        self.amplitude = (amplitude_of(self.preamp), amplitude_of(self.preamp));
        self.until_update = 0;
    }

    /// How much a tone of `frequency` hertz is raised with the gains as they
    /// are now, in decibels, the pre-amplifier included.
    pub fn response(&self, frequency: f64) -> f64 {
        self.preamp
            + self
                .bands
                .iter()
                .filter(|band| band.active())
                .map(|band| band.section.response(frequency, self.sample_rate))
                .sum::<f64>()
    }

    /// Filters the frames in `range` of a block, in place. The block holds
    /// `frames` frames, channel after channel: all of the first channel,
    /// then all of the second, and so on.
    pub fn process(&mut self, block: &mut [f32], frames: usize, range: Range<usize>) {
        let mut start = range.start;
        while start < range.end {
            if self.until_update == 0 {
                self.begin_stretch();
            }
            let length = self.until_update.min(range.end - start);
            self.filter(block, frames, start..start + length);
            self.until_update -= length;
            start += length;
        }
    }

    /// Begins a stretch of [`UPDATE_FRAMES`] frames: the gains that are
    /// moving are moved by what that many frames allow, and stand still
    /// through it.
    fn begin_stretch(&mut self) {
        let step = RAMP_DB_PER_SECOND * UPDATE_FRAMES as f64 / self.sample_rate;
        for (index, band) in self.bands.iter_mut().enumerate() {
            if band.gain != band.target {
                band.gain = approach(band.gain, band.target, step);
                band.section = Section::peaking(CENTRES[index], band.gain, self.sample_rate);
                // A band that has come to rest at 0 dB leaves the series,
                // and its memory is cleared for when it comes back.
                if band.gain == 0.0 {
                    for memory in &mut self.memory {
                        memory[index] = [0.0; 2];
                    }
                }
            }
        }
        let from = amplitude_of(self.preamp);
        self.preamp = approach(self.preamp, self.preamp_target, step);
        self.amplitude = (from, amplitude_of(self.preamp));
        self.until_update = UPDATE_FRAMES;
    }

    /// Filters frames that lie within the stretch begun.
    fn filter(&mut self, block: &mut [f32], frames: usize, range: Range<usize>) {
        let (from, to) = self.amplitude;
        let filtering = self.bands.iter().any(Band::active);
        if !filtering && from == 1.0 && to == 1.0 {
            // Nothing to do: the audio is left exactly as it is.
            return;
        }
        // How far into the stretch the first of these frames is.
        let begun = UPDATE_FRAMES - self.until_update;
        for (channel, memory) in self.memory.iter_mut().enumerate() {
            let samples = &mut block[channel * frames..][range.clone()];
            for (frame, sample) in samples.iter_mut().enumerate() {
                let mut value = f64::from(*sample);
                for (band, memory) in self.bands.iter().zip(memory.iter_mut()) {
                    if band.active() {
                        let Section { b, a } = band.section;
                        let output = b[0] * value + memory[0];
                        memory[0] = b[1] * value - a[0] * output + memory[1];
                        memory[1] = b[2] * value - a[1] * output;
                        value = output;
                    }
                }
                let along = (begun + frame + 1) as f64 / UPDATE_FRAMES as f64;
                *sample = (value * (from + (to - from) * along)) as f32;
            }
        }
    }
}
