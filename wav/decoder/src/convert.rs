//! Samples as a file stores them, turned into 32-bit float with full scale
//! at 1.
//!
//! A whole number is divided by what its lowest value is without its sign,
//! so that the lowest value is exactly -1 and the highest just under 1.
//! Float is given as it is, beyond full scale too.

use crate::riff::Encoding;

/// Turns the samples in `stored` into `values`, one for one. `stored` is
/// `sample_bytes` bytes for each value.
pub fn convert(encoding: Encoding, sample_bytes: usize, stored: &[u8], values: &mut [f32]) {
    match (encoding, sample_bytes) {
        (Encoding::Unsigned, _) => {
            for (value, sample) in values.iter_mut().zip(stored) {
                *value = (f32::from(*sample) - 128.0) / 128.0;
            }
        }
        (Encoding::Signed, 2) => {
            for (value, sample) in values.iter_mut().zip(stored.as_chunks::<2>().0) {
                *value = f32::from(i16::from_le_bytes(*sample)) / 32_768.0;
            }
        }
        (Encoding::Signed, 3) => {
            for (value, sample) in values.iter_mut().zip(stored.as_chunks::<3>().0) {
                // As the top three bytes of four, and brought down again
                // with the sign.
                let whole = i32::from_le_bytes([0, sample[0], sample[1], sample[2]]) >> 8;
                // Exact: 24 bits are what a 32-bit float holds.
                *value = whole as f32 / 8_388_608.0;
            }
        }
        (Encoding::Signed, _) => {
            for (value, sample) in values.iter_mut().zip(stored.as_chunks::<4>().0) {
                // Rounded to the nearest float, which holds 24 bits.
                *value = i32::from_le_bytes(*sample) as f32 / 2_147_483_648.0;
            }
        }
        (Encoding::Float, 4) => {
            for (value, sample) in values.iter_mut().zip(stored.as_chunks::<4>().0) {
                *value = f32::from_le_bytes(*sample);
            }
        }
        (Encoding::Float, _) => {
            for (value, sample) in values.iter_mut().zip(stored.as_chunks::<8>().0) {
                *value = f64::from_le_bytes(*sample) as f32;
            }
        }
    }
}
