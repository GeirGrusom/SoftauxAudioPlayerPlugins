//! The conversion from DSD to PCM: a chain of filters, each lowering the
//! rate, for one channel.
//!
//! The first filter takes the bits a byte at a time and gives one value a
//! byte, an eighth of the bits' rate. For each byte it reaches over, a
//! table holds what every value of that byte adds, so a value out is a few
//! look-ups and additions of whole numbers. After it come filters that
//! each halve the rate, as many as it takes to reach the rate asked for.
//!
//! No filter here feeds its output back into itself. What comes out depends
//! only on the stretch of input a value reaches over, which is what makes a
//! seek exact: see [`Plan::reach`].

use crate::filter::{self, FIRST_SUM, PASSED_HZ};

/// The byte DSD is silent with, repeated: four bits of eight set, and no
/// pitch below an eighth of the bits' rate.
pub const SILENCE: u8 = 0x69;

/// How one DSD rate is brought to one PCM rate: the filters, and what
/// follows from their lengths. Shared by a file's channels.
pub struct Plan {
    dsd_rate: f64,
    /// The first filter's taps, for telling what it lets through.
    first_taps: Vec<i32>,
    /// What each value of each byte the first filter reaches over adds: a
    /// table for the oldest byte, then for the next. A byte's first bit in
    /// time is its lowest. The first filter reaches over as many bytes as
    /// there are tables.
    tables: Vec<[i32; 256]>,
    /// The filters that halve the rate, in the order they are run, each
    /// filled out with zeroes at its start to a whole number of [`LANES`].
    halvings: Vec<Vec<f32>>,
    /// The same with all their digits, for telling what they let through.
    halving_taps: Vec<Vec<f64>>,
    /// How many bytes of a channel make one value out.
    bytes_a_value: usize,
    /// How far behind its input the chain's output is, in bytes.
    delay: usize,
}

impl Plan {
    /// The plan for bits at `dsd_rate` and PCM at `pcm_rate`, which is the
    /// bits' rate divided by a power of two that is eight or more.
    pub fn new(dsd_rate: u32, pcm_rate: u32) -> Self {
        let lowered_by = dsd_rate / pcm_rate;
        debug_assert!(
            lowered_by >= 8 && lowered_by.is_power_of_two() && lowered_by * pcm_rate == dsd_rate,
            "{dsd_rate} to {pcm_rate} is not a lowering by a power of two from eight"
        );
        let rate = f64::from(dsd_rate);
        // Nothing may be brought down into what the PCM holds: half its rate.
        let kept = f64::from(pcm_rate) / 2.0;
        let first_taps = filter::first(rate, kept);
        let tables: Vec<[i32; 256]> = first_taps
            .as_chunks::<8>()
            .0
            .iter()
            .map(|taps| {
                std::array::from_fn(|value| {
                    taps.iter()
                        .enumerate()
                        .map(|(bit, tap)| if value >> bit & 1 == 1 { *tap } else { -*tap })
                        .sum()
                })
            })
            .collect();

        let mut halving_taps = Vec::new();
        let mut stage_rate = rate / 8.0;
        while stage_rate > f64::from(pcm_rate) {
            halving_taps.push(filter::halving(stage_rate, kept));
            stage_rate /= 2.0;
        }

        // The first filter's middle is at the start of the byte half its
        // bytes back, less one; a halving filter's is at its middle tap,
        // whose samples are twice as many bytes apart for each halving
        // before it.
        let delay = tables.len() / 2 - 1
            + halving_taps
                .iter()
                .enumerate()
                .map(|(stage, taps)| (taps.len() / 2) << stage)
                .sum::<usize>();
        Self {
            dsd_rate: rate,
            first_taps,
            tables,
            // Zeroes before the taps, against values older than the filter
            // reaches over, fill each out to whole lanes.
            halvings: halving_taps
                .iter()
                .map(|taps| {
                    let filled = taps.len().next_multiple_of(LANES);
                    let zeroes = std::iter::repeat_n(0.0, filled - taps.len());
                    zeroes.chain(taps.iter().map(|tap| *tap as f32)).collect()
                })
                .collect(),
            halving_taps,
            bytes_a_value: lowered_by as usize / 8,
            delay,
        }
    }

    /// How many bytes of a channel make one value out.
    pub fn bytes_a_value(&self) -> usize {
        self.bytes_a_value
    }

    /// How many values a chain gives before the one whose middle is at the
    /// first byte it was given after [`Plan::silence_before`] bytes of
    /// silence: values that belong to the time before the audio.
    pub fn values_before(&self) -> usize {
        self.delay.div_ceil(self.bytes_a_value)
    }

    /// How many bytes of silence are to be given before the first byte of
    /// the audio, for a value's middle to be at that byte.
    pub fn silence_before(&self) -> usize {
        self.values_before() * self.bytes_a_value - self.delay
    }

    /// How many values a chain must have given before what it gives is the
    /// same as if it had been given everything from the start: before that,
    /// a value reaches back over input the chain was never given.
    pub fn reach(&self) -> usize {
        2 * self.values_before() + 1
    }

    /// How much of a tone at `pitch` Hz in the bits comes through the whole
    /// chain, at whatever pitch the lowering of the rate leaves it: 1 is
    /// all of it.
    pub fn gain(&self, pitch: f64) -> f64 {
        let first: Vec<f64> = self
            .first_taps
            .iter()
            .map(|tap| f64::from(*tap) / f64::from(FIRST_SUM))
            .collect();
        let mut gain = filter::gain(&first, self.dsd_rate, pitch);
        let mut rate = self.dsd_rate / 8.0;
        for taps in &self.halving_taps {
            gain *= filter::gain(taps, rate, pitch);
            rate /= 2.0;
        }
        gain
    }

    /// Up to where every filter is flat, in Hz.
    pub fn passed(&self) -> f64 {
        PASSED_HZ
    }
}

/// How many sums a halving filter keeps side by side.
const LANES: usize = 16;

/// One halving filter at work: what it was given last, and whether the next
/// value it is given is one it answers.
struct Halving {
    /// The values the next answer still reaches over, oldest first, then
    /// what is being worked on.
    held: Vec<f32>,
    /// It answers every second value it is given, from the first.
    answers_next: bool,
}

impl Halving {
    fn new(taps: usize) -> Self {
        Self {
            held: vec![0.0; taps - 1],
            answers_next: true,
        }
    }

    /// Takes `given`, and leaves there its answers to them.
    fn run(&mut self, taps: &[f32], given: &mut Vec<f32>) {
        let kept = taps.len() - 1;
        self.held.truncate(kept);
        self.held.extend_from_slice(given);
        let count = given.len();
        given.clear();
        let first = usize::from(!self.answers_next);
        for at in (first..count).step_by(2) {
            // The value at `at` is the oldest the answer reaches over.
            // Sixteen sums side by side, always the same sixteen and added
            // up in the same order, so that an answer is the same whenever
            // it is worked out, and so that no sum waits for another.
            let reached = &self.held[at..at + taps.len()];
            let mut sums = [0.0_f32; LANES];
            let values = reached.as_chunks::<LANES>().0;
            let weights = taps.as_chunks::<LANES>().0;
            for (values, weights) in values.iter().zip(weights) {
                for lane in 0..LANES {
                    sums[lane] += values[lane] * weights[lane];
                }
            }
            let mut width = LANES;
            while width > 1 {
                width /= 2;
                for lane in 0..width {
                    sums[lane] += sums[lane + width];
                }
            }
            given.push(sums[0]);
        }
        self.answers_next ^= count % 2 == 1;
        self.held.drain(..count);
    }
}

/// The filters at work on one channel.
pub struct Chain {
    /// The bytes the first filter's next value still reaches over, oldest
    /// first, then what is being worked on.
    bytes: Vec<u8>,
    /// Room for the first filter's sums.
    sums: Vec<i32>,
    halvings: Vec<Halving>,
}

impl Chain {
    /// A chain that has been given silence for as long as it can tell.
    pub fn new(plan: &Plan) -> Self {
        Self {
            bytes: vec![SILENCE; plan.tables.len() - 1],
            sums: Vec::new(),
            halvings: plan
                .halvings
                .iter()
                .map(|taps| Halving::new(taps.len()))
                .collect(),
        }
    }

    /// Takes the next bytes of the channel, the first bit in time the
    /// lowest of each, and puts the values they complete at the end of
    /// `values`. `scratch` is room to work in, kept by the caller so that
    /// it is made once.
    pub fn run(
        &mut self,
        plan: &Plan,
        bytes: &[u8],
        scratch: &mut Vec<f32>,
        values: &mut Vec<f32>,
    ) {
        let kept = plan.tables.len() - 1;
        self.bytes.truncate(kept);
        self.bytes.extend_from_slice(bytes);
        // Two tables at a time over all the bytes, and not one byte at a
        // time over all the tables: the sums are the same whole numbers,
        // and two tables are small enough to stay at hand while they are
        // gone through. There is an even number of tables.
        let count = bytes.len();
        self.sums.clear();
        self.sums.resize(count, 0);
        for (pair, tables) in plan.tables.as_chunks::<2>().0.iter().enumerate() {
            let older = &self.bytes[2 * pair..2 * pair + count];
            let newer = &self.bytes[2 * pair + 1..2 * pair + 1 + count];
            for ((sum, older), newer) in self.sums.iter_mut().zip(older).zip(newer) {
                *sum += tables[0][usize::from(*older)] + tables[1][usize::from(*newer)];
            }
        }
        let scale = 1.0 / FIRST_SUM as f32;
        scratch.clear();
        scratch.extend(self.sums.iter().map(|sum| *sum as f32 * scale));
        self.bytes.drain(..bytes.len());
        for (halving, taps) in self.halvings.iter_mut().zip(&plan.halvings) {
            halving.run(taps, scratch);
        }
        values.extend_from_slice(scratch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes that never repeat, from a small generator of numbers.
    fn bytes(count: usize) -> Vec<u8> {
        let mut state = 0x2545_f491_u32;
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 8) as u8
            })
            .collect()
    }

    /// What a new chain makes of `bytes` given to it in pieces of `piece`.
    fn run(plan: &Plan, bytes: &[u8], piece: usize) -> Vec<f32> {
        let mut chain = Chain::new(plan);
        let (mut scratch, mut values) = (Vec::new(), Vec::new());
        for piece in bytes.chunks(piece) {
            chain.run(plan, piece, &mut scratch, &mut values);
        }
        values
    }

    #[test]
    fn chain_gives_one_value_for_as_many_bytes_as_the_plan_says() {
        let plan = Plan::new(2_822_400, 88_200);

        let values = run(&plan, &bytes(4000), 4000);

        assert_eq!((plan.bytes_a_value(), values.len()), (4, 1000));
    }

    #[test]
    fn chain_given_its_bytes_in_pieces_of_seven_gives_the_same_values_as_given_them_at_once() {
        // Seven is odd and no multiple of the bytes to a value, so every
        // filter is left in the middle of its work between pieces.
        let plan = Plan::new(2_822_400, 88_200);
        let bytes = bytes(4000);

        assert_eq!(run(&plan, &bytes, 7), run(&plan, &bytes, 4000));
    }

    #[test]
    fn chain_given_a_byte_at_a_time_gives_the_same_values_as_given_them_at_once() {
        let plan = Plan::new(2_822_400, 88_200);
        let bytes = bytes(4000);

        assert_eq!(run(&plan, &bytes, 1), run(&plan, &bytes, 4000));
    }

    #[test]
    fn bytes_of_all_ones_come_out_as_one_once_the_filters_are_full() {
        let plan = Plan::new(2_822_400, 88_200);

        let values = run(&plan, &[0xff; 4000], 4000);

        assert!(
            (values[999] - 1.0).abs() < 1e-6,
            "the last value is {}",
            values[999]
        );
    }

    #[test]
    fn plan_for_dsd64_at_352_8_khz_has_one_byte_to_a_value() {
        assert_eq!(Plan::new(2_822_400, 352_800).bytes_a_value(), 1);
    }

    #[test]
    fn plan_for_dsd512_at_88_2_khz_has_thirty_two_bytes_to_a_value() {
        assert_eq!(Plan::new(22_579_200, 88_200).bytes_a_value(), 32);
    }

    #[test]
    fn silence_before_the_audio_and_the_delay_together_are_whole_values() {
        let plan = Plan::new(2_822_400, 88_200);

        assert_eq!(
            (plan.silence_before() + plan.delay) % plan.bytes_a_value(),
            0
        );
    }
}
