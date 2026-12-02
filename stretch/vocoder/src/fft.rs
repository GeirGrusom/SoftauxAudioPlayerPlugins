//! The discrete Fourier transform, for lengths that are a power of two.
//!
//! An iterative radix-2 transform in place, with its tables made once. It is
//! here, and not a dependency, because the plugin has none.

use std::f64::consts::PI;

/// A transform of one length.
#[derive(Debug, Clone)]
pub struct Fft {
    length: usize,
    /// Where each element goes before the passes: its index with the bits
    /// in the opposite order.
    reversed: Vec<u32>,
    /// The cosine and sine each pass turns by, pass after pass: one pair
    /// for the first, two for the second, and so on, `length - 1` in all.
    /// Each pass reads its own from first to last.
    cos: Vec<f32>,
    sin: Vec<f32>,
}

impl Fft {
    /// A transform of `length` points.
    ///
    /// # Panics
    ///
    /// When `length` is not a power of two, or is less than 2.
    pub fn new(length: usize) -> Self {
        assert!(
            length >= 2 && length.is_power_of_two(),
            "a transform's length is a power of two, and {length} is not"
        );
        let bits = length.trailing_zeros();
        let reversed = (0..length as u32)
            .map(|index| index.reverse_bits() >> (32 - bits))
            .collect();
        let (mut cos, mut sin) = (Vec::new(), Vec::new());
        let mut half = 1;
        while half < length {
            for offset in 0..half {
                let angle = -PI * offset as f64 / half as f64;
                cos.push(angle.cos() as f32);
                sin.push(angle.sin() as f32);
            }
            half *= 2;
        }
        Self {
            length,
            reversed,
            cos,
            sin,
        }
    }

    pub fn length(&self) -> usize {
        self.length
    }

    /// From a signal to its frequencies, in place: `re` and `im` hold the
    /// real and imaginary parts.
    pub fn forward(&self, re: &mut [f32], im: &mut [f32]) {
        self.run(re, im);
    }

    /// From frequencies back to the signal, in place, scaled so that it is
    /// the inverse of [`Fft::forward`].
    pub fn inverse(&self, re: &mut [f32], im: &mut [f32]) {
        // The transform the other way is the same one with the real and
        // the imaginary parts in each other's place.
        self.run(im, re);
        let scale = 1.0 / self.length as f32;
        for value in re.iter_mut().chain(im.iter_mut()) {
            *value *= scale;
        }
    }

    fn run(&self, re: &mut [f32], im: &mut [f32]) {
        let length = self.length;
        assert!(
            re.len() == length && im.len() == length,
            "the transform is of {length} points"
        );
        for (index, &reversed) in self.reversed.iter().enumerate() {
            let reversed = reversed as usize;
            if index < reversed {
                re.swap(index, reversed);
                im.swap(index, reversed);
            }
        }
        // Each pass goes through slices of equal length side by side, so
        // that no index is checked inside it.
        let mut half = 1;
        while half < length {
            let cos = &self.cos[half - 1..2 * half - 1];
            let sin = &self.sin[half - 1..2 * half - 1];
            for (re, im) in re
                .chunks_exact_mut(2 * half)
                .zip(im.chunks_exact_mut(2 * half))
            {
                let (low_re, high_re) = re.split_at_mut(half);
                let (low_im, high_im) = im.split_at_mut(half);
                let lows = low_re.iter_mut().zip(low_im);
                let highs = high_re.iter_mut().zip(high_im);
                for (((low_re, low_im), (high_re, high_im)), (cos, sin)) in
                    lows.zip(highs).zip(cos.iter().zip(sin))
                {
                    let turned_re = *high_re * cos - *high_im * sin;
                    let turned_im = *high_re * sin + *high_im * cos;
                    *high_re = *low_re - turned_re;
                    *high_im = *low_im - turned_im;
                    *low_re += turned_re;
                    *low_im += turned_im;
                }
            }
            half *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A signal that repeats nowhere in its length: a few tones that do not
    /// fit it and a ramp.
    fn signal(length: usize) -> Vec<f32> {
        (0..length)
            .map(|index| {
                let time = index as f32;
                (time * 0.37).sin() + 0.5 * (time * 1.91).cos() + time / length as f32
            })
            .collect()
    }

    #[test]
    fn signal_transformed_and_transformed_back_is_the_signal() {
        let fft = Fft::new(2048);
        let original = signal(2048);
        let (mut re, mut im) = (original.clone(), vec![0.0; 2048]);

        fft.forward(&mut re, &mut im);
        fft.inverse(&mut re, &mut im);

        let worst = re
            .iter()
            .zip(&original)
            .map(|(back, original)| (back - original).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-5, "the largest error was {worst}");
    }

    #[test]
    fn tone_that_fits_the_length_a_whole_number_of_times_is_in_the_bin_of_that_number() {
        let fft = Fft::new(64);
        let mut re: Vec<f32> = (0..64)
            .map(|index| (2.0 * PI * 5.0 * index as f64 / 64.0).cos() as f32)
            .collect();
        let mut im = vec![0.0; 64];

        fft.forward(&mut re, &mut im);

        // Half the length in the bin and as much in its mirror image.
        let loudest = (0..32)
            .max_by(|a, b| re[*a].abs().total_cmp(&re[*b].abs()))
            .unwrap();
        assert_eq!((loudest, re[5].round()), (5, 32.0));
    }

    #[test]
    fn constant_signal_is_all_in_the_first_bin() {
        let fft = Fft::new(16);
        let (mut re, mut im) = (vec![0.25; 16], vec![0.0; 16]);

        fft.forward(&mut re, &mut im);

        assert_eq!(re[0], 4.0);
    }

    #[test]
    #[should_panic(expected = "a transform's length is a power of two, and 100 is not")]
    fn length_that_is_not_a_power_of_two_is_refused_naming_it() {
        let _ = Fft::new(100);
    }
}
