//! What each way of storing a sample comes out as.

mod support;

use softaux_wav_testing::{File, PCM, float32, float64, whole};

use support::*;

/// What one channel of whole numbers of `bits` bits is played as.
fn played_as(bits: u16, values: &[i32]) -> Vec<f32> {
    let bytes = usize::from(bits.div_ceil(8));
    played(&File::pcm(1, 48_000, bits, whole(values, bytes)).bytes())
}

// nornheim: SOFT-134/AC1
#[test]
fn eight_bit_samples_have_128_taken_away_and_are_divided_by_128() {
    assert_eq!(played_as(8, &[64, -32, 1]), [0.5, -0.25, 1.0 / 128.0]);
}

// nornheim: SOFT-134/AC1
#[test]
fn sixteen_bit_samples_are_divided_by_32768() {
    assert_eq!(
        played_as(16, &[16_384, -8192, 1, -1]),
        [0.5, -0.25, 1.0 / 32_768.0, -1.0 / 32_768.0]
    );
}

// nornheim: SOFT-134/AC1
#[test]
fn twenty_four_bit_samples_are_divided_by_8388608() {
    assert_eq!(
        played_as(24, &[4_194_304, -2_097_152, 1, -1]),
        [0.5, -0.25, 1.0 / 8_388_608.0, -1.0 / 8_388_608.0]
    );
}

// nornheim: SOFT-134/AC1
#[test]
fn thirty_two_bit_samples_are_divided_by_2147483648() {
    assert_eq!(
        played_as(32, &[1_073_741_824, -536_870_912, 256, -256]),
        [
            0.5,
            -0.25,
            256.0 / 2_147_483_648.0,
            -256.0 / 2_147_483_648.0
        ]
    );
}

// nornheim: SOFT-134/AC1
#[test]
fn thirty_two_bit_sample_with_more_than_24_bits_in_use_is_the_nearest_float() {
    // 2^30 + 1 and 2^30 + 96: a float this size has steps of 128.
    assert_eq!(
        played_as(32, &[1_073_741_825, 1_073_741_920]),
        [0.5, 1_073_741_952.0 / 2_147_483_648.0]
    );
}

// nornheim: SOFT-134/AC1
#[test]
fn thirty_two_bit_float_samples_are_given_as_they_are() {
    let values = [0.5, -0.25, 1.0e-6, -0.999];
    let file = File::float(1, 48_000, 32, float32(&values)).bytes();

    assert_eq!(played(&file), values);
}

// nornheim: SOFT-134/AC1
#[test]
fn sixty_four_bit_float_samples_are_given_as_the_nearest_32_bit_float() {
    let values = [0.5, -0.25, 0.1, -1.0 / 3.0];
    let file = File::float(1, 48_000, 64, float64(&values)).bytes();

    assert_eq!(played(&file), values.map(|value| value as f32));
}

// nornheim: SOFT-134/AC1
#[test]
fn twenty_bits_stored_in_three_bytes_are_read_as_the_three_bytes() {
    // 20 bits are the upper 20 of the 24: half of full scale is the same
    // number as in 24 bits.
    let file = File::extensible(PCM, 1, 48_000, 24, 20, whole(&[4_194_304, -16], 3)).bytes();

    assert_eq!(played(&file), [0.5, -16.0 / 8_388_608.0]);
}

// nornheim: SOFT-134/AC2
#[test]
fn smallest_value_of_each_whole_number_form_is_minus_one() {
    let smallest = [
        played_as(8, &[-128]),
        played_as(16, &[i32::from(i16::MIN)]),
        played_as(24, &[-8_388_608]),
        played_as(32, &[i32::MIN]),
    ];

    assert_eq!(smallest, [[-1.0], [-1.0], [-1.0], [-1.0]]);
}

// nornheim: SOFT-134/AC2
#[test]
fn largest_value_of_8_16_and_24_bits_is_one_step_under_one() {
    let largest = [
        played_as(8, &[127]),
        played_as(16, &[i32::from(i16::MAX)]),
        played_as(24, &[8_388_607]),
    ];

    assert_eq!(
        largest,
        [
            [1.0 - 1.0 / 128.0],
            [1.0 - 1.0 / 32_768.0],
            [1.0 - 1.0 / 8_388_608.0]
        ]
    );
}

// nornheim: SOFT-134/AC2
#[test]
fn largest_value_of_32_bits_is_one_as_the_nearest_float() {
    assert_eq!(played_as(32, &[i32::MAX]), [1.0]);
}

// nornheim: SOFT-134/AC3
#[test]
fn eight_bit_sample_stored_as_128_is_zero() {
    let file = File::pcm(1, 8000, 8, vec![128]).bytes();

    assert_eq!(played(&file), [0.0]);
}

// nornheim: SOFT-134/AC4
#[test]
fn float_samples_beyond_full_scale_are_given_unchanged() {
    let values = [1.5, -2.0, 1.0];
    let file = File::float(1, 48_000, 32, float32(&values)).bytes();

    assert_eq!(played(&file), values);
}

// nornheim: SOFT-134/AC5
#[test]
fn six_channels_are_given_in_the_order_they_are_stored() {
    // Two frames; each channel holds its own number.
    let stored: Vec<i32> = (0..12).map(|value| (value % 6 + 1) * 1024).collect();
    let file = File::extensible(PCM, 6, 48_000, 16, 16, whole(&stored, 2)).bytes();

    let expected: Vec<f32> = stored
        .iter()
        .map(|value| *value as f32 / 32_768.0)
        .collect();
    assert_eq!(played(&file), expected);
}

// nornheim: SOFT-134/AC6
#[test]
fn read_with_room_for_more_frames_than_remain_gives_those_that_remain() {
    let file = File::pcm(2, 48_000, 16, whole(&[1, 2, 3, 4, 5, 6], 2)).bytes();
    let mut file = open(&file);
    let mut frames = [0.0; 4];
    file.read(&mut frames).unwrap();

    let mut frames = [0.0; 64];
    assert_eq!(file.read(&mut frames).unwrap(), 2);
}

// nornheim: SOFT-134/AC6
#[test]
fn read_at_the_end_gives_no_values() {
    let file = File::pcm(2, 48_000, 16, whole(&[1, 2, 3, 4], 2)).bytes();
    let mut file = open(&file);
    let mut frames = [0.0; 64];
    file.read(&mut frames).unwrap();

    assert_eq!(file.read(&mut frames).unwrap(), 0);
}

// nornheim: SOFT-134/AC6
#[test]
fn read_with_room_for_part_of_a_frame_more_gives_whole_frames() {
    let file = File::pcm(2, 48_000, 16, whole(&[1, 2, 3, 4, 5, 6], 2)).bytes();
    let mut file = open(&file);

    let mut frames = [0.0; 5];
    assert_eq!(file.read(&mut frames).unwrap(), 4);
}
