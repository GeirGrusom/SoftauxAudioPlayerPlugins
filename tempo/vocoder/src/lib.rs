//! A phase vocoder: changes the tempo of audio without changing its pitch,
//! and its pitch without changing its tempo.
//!
//! This is the arithmetic of the Softaux tempo and pitch plugin, kept apart
//! from the plugin so that it builds and is tested natively. It has no
//! dependencies and uses no `unsafe`.
//!
//! # How it works
//!
//! The audio is cut into windows that overlap, each turned into its
//! frequencies. The windows are laid down again at a spacing of their own:
//! further apart than they were cut makes the audio longer, closer makes it
//! shorter. Laid down at another spacing, a tone would not meet itself from
//! one window to the next, so each frequency's phase is turned by what the
//! change of spacing costs it.
//!
//! The phase is worked out at the peaks of the spectrum, which is where the
//! tones are, and the bins around a peak are turned by as much as their
//! peak: a tone is spread over several bins, and turned apart they would no
//! longer add up to it. All channels are turned alike, by what their
//! spectra say together, so that what is between the channels, the stereo
//! image, is kept.
//!
//! That changes the length. To change the pitch, the audio is made longer
//! or shorter by the pitch as well, and then read back faster or slower by
//! as much, which moves every frequency and gives the length the tempo
//! alone asks for.
//!
//! # What it does not do
//!
//! It does not look for transients, so a drum hit is spread over the
//! windows it falls in and sounds softer than it was. It does not keep the
//! character of a voice when its pitch is moved.

pub mod fft;

use std::collections::VecDeque;
use std::f64::consts::PI;

use fft::Fft;

/// The slowest and the fastest tempo, and the lowest and the highest pitch,
/// that are acted on. A value outside is brought inside.
pub const MIN_RATE: f64 = 0.25;
pub const MAX_RATE: f64 = 4.0;

/// How many windows overlap at any point of the output.
const OVERLAP: usize = 4;

/// The windows that are thrown away at the start: the output begins where
/// the first window that is centred on the start of the input has its
/// centre, and with every window that overlaps it there.
const SKIPPED_HOPS: u64 = 1 + OVERLAP as u64 / 2;

/// How much a Hann window squared adds up to, laid down [`OVERLAP`] to a
/// window: what the output is divided by.
const WINDOW_SUM: f32 = 1.5;

/// The zero crossings of the reading kernel to each side, at a pitch that
/// does not raise.
const KERNEL_CROSSINGS: f64 = 8.0;

/// The positions between two samples the reading kernel is worked out for.
const KERNEL_PHASES: usize = 64;

/// What is asked for: how fast the audio is to play and what its
/// frequencies are to be multiplied by. 1 is unchanged for both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rate {
    pub tempo: f64,
    pub pitch: f64,
}

impl Rate {
    pub const UNCHANGED: Self = Self {
        tempo: 1.0,
        pitch: 1.0,
    };

    fn fitted(self) -> Self {
        let fit = |value: f64| {
            if value.is_finite() {
                value.clamp(MIN_RATE, MAX_RATE)
            } else {
                1.0
            }
        };
        Self {
            tempo: fit(self.tempo),
            pitch: fit(self.pitch),
        }
    }
}

/// What a call returns.
#[derive(Debug, Clone, PartialEq)]
pub struct Stretched {
    /// The frames that are ready, channel after channel.
    pub samples: Vec<f32>,
    /// Where in the input the first of them is from, in frames of input
    /// since the stretcher was made or last reset. With no frames, where
    /// the next one will be from.
    pub position: f64,
}

/// A stretch of the lengthened audio and where in the input it is from.
#[derive(Debug, Clone, Copy)]
struct Segment {
    /// The index of its first frame in the lengthened audio.
    start: u64,
    /// Where in the input that frame is from.
    position: f64,
    /// Frames of input to a frame of lengthened audio.
    slope: f64,
}

/// The kernel the lengthened audio is read back with, for one pitch.
#[derive(Debug, Clone)]
struct Kernel {
    pitch: f64,
    /// Samples taken to each side of the place read.
    reach: usize,
    /// For each position between two samples, and one more for the next
    /// sample itself: the weight of each sample taken.
    weights: Vec<f32>,
}

impl Kernel {
    /// A windowed sinc that passes what the output can hold: everything
    /// when the pitch is lowered, and less the more it is raised, since
    /// reading faster would otherwise fold the top of the spectrum back.
    fn new(pitch: f64) -> Self {
        let cutoff = (1.0 / pitch).min(1.0);
        let reach = (KERNEL_CROSSINGS / cutoff).ceil() as usize;
        let taps = 2 * reach;
        let mut weights = Vec::with_capacity((KERNEL_PHASES + 1) * taps);
        for phase in 0..=KERNEL_PHASES {
            let between = phase as f64 / KERNEL_PHASES as f64;
            let row: Vec<f64> = (0..taps)
                .map(|tap| {
                    // The sample `tap - reach + 1` places from the one
                    // before the place read.
                    let distance = tap as f64 - reach as f64 + 1.0 - between;
                    let sinc = if distance == 0.0 {
                        1.0
                    } else {
                        (PI * cutoff * distance).sin() / (PI * cutoff * distance)
                    };
                    cutoff * sinc * kaiser(distance / reach as f64)
                })
                .collect();
            // Every position weighs a constant signal the same.
            let sum: f64 = row.iter().sum();
            weights.extend(row.iter().map(|weight| (weight / sum) as f32));
        }
        Self {
            pitch,
            reach,
            weights,
        }
    }

    fn taps(&self) -> usize {
        2 * self.reach
    }

    /// The weights for a place `between` two samples, from 0 to 1: those
    /// of the two positions nearest, and how much of the second.
    fn rows(&self, between: f64) -> (&[f32], &[f32], f32) {
        let scaled = between * KERNEL_PHASES as f64;
        let phase = (scaled as usize).min(KERNEL_PHASES - 1);
        let taps = self.taps();
        (
            &self.weights[phase * taps..][..taps],
            &self.weights[(phase + 1) * taps..][..taps],
            (scaled - phase as f64) as f32,
        )
    }
}

/// A Kaiser window at `position`, from -1 to 1, and nothing outside.
fn kaiser(position: f64) -> f64 {
    const BETA: f64 = 8.0;
    if position.abs() >= 1.0 {
        return 0.0;
    }
    bessel(BETA * (1.0 - position * position).sqrt()) / bessel(BETA)
}

/// The modified Bessel function of the first kind and order zero, by its
/// series.
fn bessel(x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for step in 1..32 {
        term *= (x / (2.0 * f64::from(step))).powi(2);
        sum += term;
    }
    sum
}

/// An angle brought to between minus and plus half a turn.
fn wrapped(angle: f64) -> f64 {
    angle - 2.0 * PI * (angle / (2.0 * PI)).round()
}

/// A stretcher for one stream of audio.
pub struct Stretcher {
    channels: usize,
    /// The length of a window, and the spacing they are laid down at.
    window_frames: usize,
    hop: usize,
    window: Vec<f32>,
    fft: Fft,

    /// The input not yet done with, for each channel, and the index in the
    /// stream of the first frame held. The stream begins with silence that
    /// is not part of the input: see `lead`.
    input: Vec<Vec<f32>>,
    input_base: u64,
    /// The silence the stream begins with, in frames; none until the first
    /// input arrives.
    lead: Option<f64>,
    /// Where in the stream the next window is cut, and where the one
    /// before it was.
    cut_at: f64,
    cut_before: Option<u64>,
    /// How many windows have been cut.
    windows: u64,
    /// Frames of input given.
    given: u64,

    /// The spectrum of the window before, for each channel: real and
    /// imaginary parts of the bins up to half the sampling rate.
    before: Vec<(Vec<f32>, Vec<f32>)>,
    /// How far each bin has been turned.
    turn: Vec<f32>,
    /// The windows laid down and not yet complete, for each channel.
    laid: Vec<Vec<f32>>,
    /// Working space: the power of each bin, and the peaks among them.
    power: Vec<f32>,
    peaks: Vec<usize>,
    spectra: Vec<(Vec<f32>, Vec<f32>)>,

    /// The lengthened audio not yet read back, for each channel, the index
    /// of the first frame held, and where in the input each stretch of it
    /// is from.
    long: Vec<Vec<f32>>,
    long_base: u64,
    segments: VecDeque<Segment>,
    /// Where the lengthened audio ends for good, once no more input comes.
    long_end: Option<f64>,
    /// Where in the lengthened audio the next frame of output is read.
    read_at: f64,
    kernel: Option<Kernel>,

    /// The position given with the last frames returned.
    last_position: f64,
}

impl Stretcher {
    /// A stretcher for audio of this sampling rate and number of channels.
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        // A window of some forty milliseconds: long enough to tell the
        // tones of a low note apart, short enough to follow the music.
        let window_frames = match sample_rate {
            0..=50_000 => 2048,
            50_001..=100_000 => 4096,
            _ => 8192,
        };
        let bins = window_frames / 2 + 1;
        Self {
            channels,
            window_frames,
            hop: window_frames / OVERLAP,
            // A Hann window that goes on into the next one without a seam.
            window: (0..window_frames)
                .map(|index| {
                    (0.5 - 0.5 * (2.0 * PI * index as f64 / window_frames as f64).cos()) as f32
                })
                .collect(),
            fft: Fft::new(window_frames),
            input: vec![Vec::new(); channels],
            input_base: 0,
            lead: None,
            cut_at: 0.0,
            cut_before: None,
            windows: 0,
            given: 0,
            before: vec![(vec![0.0; bins], vec![0.0; bins]); channels],
            turn: vec![0.0; bins],
            laid: vec![vec![0.0; window_frames]; channels],
            power: vec![0.0; bins],
            peaks: Vec::new(),
            spectra: vec![(vec![0.0; window_frames], vec![0.0; window_frames]); channels],
            long: vec![Vec::new(); channels],
            long_base: 0,
            segments: VecDeque::new(),
            long_end: None,
            read_at: 0.0,
            kernel: None,
            last_position: 0.0,
        }
    }

    /// The length of a window, in frames. A position given with a block is
    /// right to well within this.
    pub fn window_frames(&self) -> usize {
        self.window_frames
    }

    /// Forgets everything taken in. The next input is counted from 0.
    pub fn reset(&mut self) {
        for channel in &mut self.input {
            channel.clear();
        }
        self.input_base = 0;
        self.lead = None;
        self.cut_at = 0.0;
        self.cut_before = None;
        self.windows = 0;
        self.given = 0;
        self.turn.fill(0.0);
        for laid in &mut self.laid {
            laid.fill(0.0);
        }
        for channel in &mut self.long {
            channel.clear();
        }
        self.long_base = 0;
        self.segments.clear();
        self.long_end = None;
        self.read_at = 0.0;
        self.last_position = 0.0;
    }

    /// Takes a block of input, channel after channel, and returns the
    /// output that is ready.
    pub fn process(&mut self, samples: &[f32], rate: Rate) -> Stretched {
        let rate = rate.fitted();
        let frames = samples.len() / self.channels;
        self.begin(rate);
        for (channel, held) in self.input.iter_mut().enumerate() {
            held.extend_from_slice(&samples[channel * frames..][..frames]);
        }
        self.given += frames as u64;
        self.cut_windows(rate);
        self.read_back(rate)
    }

    /// Returns the output still held back, when no more input is coming:
    /// all of it, so that the next call returns none. The stretcher is as
    /// after a reset afterwards.
    pub fn drain(&mut self, rate: Rate) -> Stretched {
        let rate = rate.fitted();
        if self.lead.is_none() {
            return Stretched {
                samples: Vec::new(),
                position: self.last_position,
            };
        }
        // Silence after the input brings its last frames through every
        // window that takes part in them.
        let given = self.given as f64;
        let reaches_the_end = |segments: &VecDeque<Segment>, hop: usize| {
            segments
                .back()
                .is_some_and(|last| last.position + hop as f64 * last.slope >= given)
        };
        // At the slowest rate the windows are cut closest together: this
        // many are enough for a window's length of input at any rate.
        let most = 8 * OVERLAP * (MAX_RATE / MIN_RATE) as usize;
        for _ in 0..most {
            if reaches_the_end(&self.segments, self.hop) {
                break;
            }
            for held in &mut self.input {
                held.resize(held.len() + self.window_frames, 0.0);
            }
            self.cut_windows(rate);
        }
        // The lengthened audio ends where the input does.
        let end = self
            .segments
            .iter()
            .rev()
            .find(|segment| segment.position <= given)
            .map_or(0.0, |segment| {
                segment.start as f64 + (given - segment.position) / segment.slope
            });
        self.long_end = Some(end);
        let stretched = self.read_back(rate);
        let position = stretched.position;
        self.reset();
        self.last_position = position;
        Stretched {
            samples: stretched.samples,
            position,
        }
    }

    /// Starts the stream, at the first input: with silence before it, so
    /// that the window centred on the start of the input is not the first.
    /// The windows before it are what makes the start as loud as the rest.
    fn begin(&mut self, rate: Rate) {
        if self.lead.is_some() {
            return;
        }
        let spacing = self.spacing(rate);
        let lead = self.window_frames as f64 / 2.0 + spacing;
        for held in &mut self.input {
            held.resize(lead.ceil() as usize, 0.0);
        }
        // The windows are cut from where the silence would begin if it
        // were not a whole number of frames.
        self.cut_at = lead.ceil() - lead;
        self.lead = Some(lead.ceil());
    }

    /// How far apart the windows are cut from the input: closer than they
    /// are laid down makes the audio longer.
    fn spacing(&self, rate: Rate) -> f64 {
        self.hop as f64 * rate.tempo / rate.pitch
    }

    /// Cuts every window the input held is enough for, turns it, and lays
    /// it down.
    fn cut_windows(&mut self, rate: Rate) {
        let spacing = self.spacing(rate);
        let window_frames = self.window_frames;
        loop {
            let start = self.cut_at.floor() as u64;
            let offset = (start - self.input_base) as usize;
            if offset + window_frames > self.input[0].len() {
                break;
            }
            for channel in 0..self.channels {
                let (re, im) = &mut self.spectra[channel];
                for (index, value) in re.iter_mut().enumerate() {
                    *value = self.input[channel][offset + index] * self.window[index];
                }
                im.fill(0.0);
                self.fft.forward(re, im);
            }
            let moved = self.cut_before.map(|before| start - before);
            self.turn_phases(moved);
            for channel in 0..self.channels {
                let bins = window_frames / 2 + 1;
                let (re, im) = &mut self.spectra[channel];
                // The upper half mirrors the lower, as it does for a
                // signal that is real.
                for bin in 1..bins - 1 {
                    re[window_frames - bin] = re[bin];
                    im[window_frames - bin] = -im[bin];
                }
                self.fft.inverse(re, im);
                for (index, laid) in self.laid[channel].iter_mut().enumerate() {
                    *laid += re[index] * self.window[index] / WINDOW_SUM;
                }
            }
            self.give_up_a_hop(spacing);

            self.cut_before = Some(start);
            self.cut_at += spacing;
            self.windows += 1;
            // What lies before the next window is done with.
            let done = (self.cut_at.floor() as u64 - self.input_base) as usize;
            if done >= window_frames {
                for held in &mut self.input {
                    held.drain(..done);
                }
                self.input_base += done as u64;
            }
        }
    }

    /// Turns the phases of the window just cut by what laying it down at
    /// another spacing than it was cut costs. `moved` is how many frames
    /// lie between this window and the one before it; none for the first.
    fn turn_phases(&mut self, moved: Option<u64>) {
        let bins = self.window_frames / 2 + 1;
        // The power of each bin, over all the channels.
        self.power.fill(0.0);
        for (re, im) in &self.spectra {
            for bin in 0..bins {
                self.power[bin] += re[bin] * re[bin] + im[bin] * im[bin];
            }
        }
        // The peaks: bins louder than the two to each side.
        self.peaks.clear();
        for bin in 0..bins {
            let power = self.power[bin];
            let louder_than =
                |other: usize| other >= bins || other == bin || power > self.power[other];
            if power > 0.0
                && louder_than(bin.wrapping_sub(2))
                && louder_than(bin.wrapping_sub(1))
                && louder_than(bin + 1)
                && louder_than(bin + 2)
            {
                self.peaks.push(bin);
            }
        }

        match moved {
            Some(moved) if moved > 0 && !self.peaks.is_empty() => {
                let moved = moved as f64;
                let ratio = self.hop as f64 / moved - 1.0;
                for &peak in &self.peaks {
                    // How far the phase went from the window before to
                    // this one, by all the channels together.
                    let (mut real, mut imaginary) = (0.0f64, 0.0f64);
                    for (now, before) in self.spectra.iter().zip(&self.before) {
                        let (re, im) = (f64::from(now.0[peak]), f64::from(now.1[peak]));
                        let (before_re, before_im) =
                            (f64::from(before.0[peak]), f64::from(before.1[peak]));
                        real += re * before_re + im * before_im;
                        imaginary += im * before_re - re * before_im;
                    }
                    let advance = imaginary.atan2(real);
                    // What the bin's own frequency accounts for, and what
                    // is over: the tone is that much off the bin's centre.
                    let expected = 2.0 * PI * peak as f64 / self.window_frames as f64 * moved;
                    let off_centre = wrapped(advance - expected);
                    let turn = f64::from(self.turn[peak]) + ratio * (expected + off_centre);
                    self.turn[peak] = wrapped(turn) as f32;
                }
                // Every bin is turned as its peak is: the nearest one.
                let mut from = 0;
                for (index, &peak) in self.peaks.iter().enumerate() {
                    let to = match self.peaks.get(index + 1) {
                        Some(next) => (peak + next) / 2,
                        None => bins - 1,
                    };
                    let turn = self.turn[peak];
                    self.turn[from..=to].fill(turn);
                    from = to + 1;
                }
            }
            // Silence has no phase to carry on.
            Some(_) => {}
            // The first window is laid down as it was cut.
            None => self.turn.fill(0.0),
        }

        for ((re, im), before) in self.spectra.iter_mut().zip(&mut self.before) {
            before.0.copy_from_slice(&re[..bins]);
            before.1.copy_from_slice(&im[..bins]);
            let (mut turned, mut cos, mut sin) = (0.0f32, 1.0f32, 0.0f32);
            for bin in 0..bins {
                let turn = self.turn[bin];
                if turn == 0.0 {
                    continue;
                }
                if turn != turned {
                    turned = turn;
                    (sin, cos) = turn.sin_cos();
                }
                (re[bin], im[bin]) = (re[bin] * cos - im[bin] * sin, re[bin] * sin + im[bin] * cos);
            }
        }
    }

    /// Takes the frames no later window will add to, a hop of them, into
    /// the lengthened audio, with where in the input they are from.
    fn give_up_a_hop(&mut self, spacing: f64) {
        let hop = self.hop;
        if self.windows >= SKIPPED_HOPS {
            let slope = spacing / hop as f64;
            // The window's centre is at its centre in the input. The
            // frames given up now lie half a window before it.
            let centre =
                self.cut_at + self.window_frames as f64 / 2.0 - self.lead.unwrap_or_default();
            self.segments.push_back(Segment {
                start: (self.windows - SKIPPED_HOPS) * hop as u64,
                position: centre - self.window_frames as f64 / 2.0 * slope,
                slope,
            });
            for (long, laid) in self.long.iter_mut().zip(&self.laid) {
                long.extend_from_slice(&laid[..hop]);
            }
        }
        for laid in &mut self.laid {
            laid.copy_within(hop.., 0);
            let length = laid.len();
            laid[length - hop..].fill(0.0);
        }
    }

    /// Where in the input a place in the lengthened audio is from.
    fn position_of(&self, place: f64) -> f64 {
        let segment = self
            .segments
            .iter()
            .rev()
            .find(|segment| segment.start as f64 <= place)
            .or(self.segments.front());
        segment.map_or(0.0, |segment| {
            segment.position + (place - segment.start as f64) * segment.slope
        })
    }

    /// Reads the lengthened audio back at the pitch, as far as it goes, and
    /// returns what that gives.
    fn read_back(&mut self, rate: Rate) -> Stretched {
        let held = self.long_base + self.long[0].len() as u64;
        let unchanged = rate.pitch == 1.0;
        if !unchanged
            && self
                .kernel
                .as_ref()
                .is_none_or(|kernel| kernel.pitch != rate.pitch)
        {
            self.kernel = Some(Kernel::new(rate.pitch));
        }
        let reach = if unchanged {
            0
        } else {
            self.kernel.as_ref().map_or(0, |kernel| kernel.reach)
        };
        // A frame can be read when everything the kernel takes is there;
        // once the audio has ended, what is beyond its end is silence.
        let limit = match self.long_end {
            Some(end) => end,
            None => held as f64 - reach as f64,
        };

        let position = self.position_of(self.read_at);
        let mut out: Vec<Vec<f32>> = vec![Vec::new(); self.channels];
        while self.read_at < limit {
            let whole = self.read_at.floor();
            let index = whole as u64;
            if unchanged {
                if index >= held {
                    break;
                }
                for (out, long) in out.iter_mut().zip(&self.long) {
                    out.push(long[(index - self.long_base) as usize]);
                }
            } else if let Some(kernel) = &self.kernel {
                let (first, second, share) = kernel.rows(self.read_at - whole);
                // The frame the first weight is for, counted from the
                // first frame held.
                let from = index as i64 + 1 - reach as i64 - self.long_base as i64;
                for (out, long) in out.iter_mut().zip(&self.long) {
                    let taken = usize::try_from(from)
                        .ok()
                        .and_then(|from| long.get(from..from + kernel.taps()));
                    let sum = match taken {
                        // Nearly always: everything the kernel takes is
                        // held, and is gone through side by side with the
                        // weights.
                        Some(taken) => taken.iter().zip(first.iter().zip(second)).fold(
                            0.0f32,
                            |sum, (sample, (first, second))| {
                                sum + sample * (first + (second - first) * share)
                            },
                        ),
                        // At the start and the end: silence before the
                        // start and beyond what is held.
                        None => (0..kernel.taps()).fold(0.0f32, |sum, tap| {
                            let sample = usize::try_from(from + tap as i64)
                                .ok()
                                .and_then(|offset| long.get(offset))
                                .copied()
                                .unwrap_or(0.0);
                            sum + sample * (first[tap] + (second[tap] - first[tap]) * share)
                        }),
                    };
                    out.push(sum);
                }
            }
            self.read_at += rate.pitch;
        }

        // What lies before everything the kernel will still take is done
        // with.
        let keep_from = (self.read_at.floor() as u64).saturating_sub(reach as u64);
        let done = (keep_from.saturating_sub(self.long_base) as usize).min(self.long[0].len());
        if done > 0 {
            for long in &mut self.long {
                long.drain(..done);
            }
            self.long_base += done as u64;
        }
        while self.segments.len() > 1
            && self.segments[1].start <= keep_from.min(self.read_at.floor() as u64)
        {
            self.segments.pop_front();
        }

        // A position never goes backwards, and is inside the input given.
        let position = position
            .min(self.given as f64)
            .max(self.last_position)
            .max(0.0);
        if !out[0].is_empty() {
            self.last_position = position;
        }
        Stretched {
            samples: out.concat(),
            position,
        }
    }
}
