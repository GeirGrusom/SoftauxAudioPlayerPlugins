//! Frames: headers, the four kinds of subframe, residuals, stereo and the
//! checksums.

mod support;

use softaux_flac::{ChannelAssignment, FrameError, parse_frame_header};
use support::writer::{Coding, Frame, Partition, Residual, Stereo, samples};
use support::{decode, decode_error, decode_frame, stream_of};

/// A mono 16-bit frame of 16 samples.
fn mono_frame() -> Frame {
    Frame::verbatim(0, 16, vec![samples(1, 16, 16)])
}

fn predicted(coding: Coding, block_size: usize, bits: u32) -> Frame {
    Frame {
        coding,
        ..Frame::verbatim(0, bits, vec![samples(7, block_size, bits)])
    }
}

fn fixed(order: usize) -> Frame {
    predicted(
        Coding::Fixed {
            order,
            residual: Residual::default(),
        },
        64,
        16,
    )
}

fn linear(order: usize) -> Frame {
    // Coefficients that keep the prediction small whatever the order.
    let coefficients = (0..order as i64).map(|index| 3 - (index % 7)).collect();
    predicted(
        Coding::Linear {
            coefficients,
            precision: 5,
            shift: 4,
            residual: Residual {
                partitions: Partition::Rice(9),
                ..Residual::default()
            },
        },
        64,
        16,
    )
}

fn with_residual(residual: Residual) -> Frame {
    predicted(Coding::Fixed { order: 2, residual }, 64, 16)
}

fn stereo(stereo: Stereo, left: Vec<i64>, right: Vec<i64>, bits: u32) -> Frame {
    Frame {
        stereo,
        ..Frame::verbatim(0, bits, vec![left, right])
    }
}

// Headers.

// nornheim: SOFT-41
#[test]
fn frame_header_of_fixed_block_size_stream_gives_the_frame_number() {
    let frame = Frame {
        number: 1_000_000,
        ..mono_frame()
    };

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(
        (header.variable_block_size, header.number),
        (false, 1_000_000)
    );
}

// nornheim: SOFT-41
#[test]
fn frame_header_of_variable_block_size_stream_gives_the_first_sample() {
    let frame = Frame {
        variable_block_size: true,
        number: 0xf_1234_5678,
        ..mono_frame()
    };

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(
        (header.variable_block_size, header.number),
        (true, 0xf_1234_5678)
    );
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_block_size_from_the_table_gives_that_block_size() {
    let frame = Frame::verbatim(0, 16, vec![samples(1, 1152, 16)]);

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(header.block_size, 1152);
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_block_size_in_eight_bits_at_its_end_gives_that_block_size() {
    let frame = Frame::verbatim(0, 16, vec![samples(1, 100, 16)]);

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(header.block_size, 100);
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_block_size_in_sixteen_bits_at_its_end_gives_that_block_size() {
    let frame = Frame::verbatim(0, 16, vec![samples(1, 5000, 16)]);

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(header.block_size, 5000);
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_sample_rate_from_the_table_gives_that_rate() {
    let frame = Frame {
        sample_rate: Some(48_000),
        ..mono_frame()
    };

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(header.sample_rate, Some(48_000));
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_sample_rate_in_hertz_at_its_end_gives_that_rate() {
    let frame = Frame {
        sample_rate: Some(35_467),
        ..mono_frame()
    };

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(header.sample_rate, Some(35_467));
}

// nornheim: SOFT-41
#[test]
fn frame_header_that_refers_to_the_stream_gives_no_sample_rate_or_bit_depth() {
    let header = parse_frame_header(&mono_frame().to_bytes()).unwrap();

    assert_eq!((header.sample_rate, header.bits_per_sample), (None, None));
}

// nornheim: SOFT-41
#[test]
fn frame_header_that_states_its_bit_depth_gives_that_bit_depth() {
    let frame = Frame {
        state_bit_depth: true,
        ..Frame::verbatim(0, 24, vec![samples(1, 16, 24)])
    };

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(header.bits_per_sample, Some(24));
}

// nornheim: SOFT-41
#[test]
fn frame_header_of_independent_channels_gives_their_number() {
    let frame = Frame::verbatim(0, 16, vec![samples(1, 16, 16); 6]);

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(header.channels, ChannelAssignment::Independent(6));
}

// nornheim: SOFT-41
#[test]
fn frame_header_of_a_mid_side_frame_gives_that_assignment() {
    let frame = stereo(Stereo::MidSide, samples(1, 16, 16), samples(2, 16, 16), 16);

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(header.channels, ChannelAssignment::MidSide);
}

// nornheim: SOFT-41
#[test]
fn frame_header_gives_its_own_length_with_the_checksum() {
    // Four fixed bytes, three of number, two of block size, one of checksum.
    let frame = Frame {
        number: 0x1000,
        ..Frame::verbatim(0, 16, vec![samples(1, 5000, 16)])
    };

    let header = parse_frame_header(&frame.to_bytes()).unwrap();

    assert_eq!(header.length, 10);
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_a_changed_byte_is_invalid_by_its_checksum() {
    let mut bytes = mono_frame().to_bytes();
    bytes[4] ^= 0x01;

    assert_eq!(
        parse_frame_header(&bytes),
        Err(FrameError::Invalid("the header checksum does not match"))
    );
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_the_reserved_block_size_is_invalid_naming_it() {
    let mut bytes = mono_frame().to_bytes();
    bytes[2] &= 0x0f;

    assert_eq!(
        parse_frame_header(&bytes),
        Err(FrameError::Invalid("the header uses a reserved block size"))
    );
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_the_forbidden_sample_rate_is_invalid_naming_it() {
    let mut bytes = mono_frame().to_bytes();
    bytes[2] |= 0x0f;

    assert_eq!(
        parse_frame_header(&bytes),
        Err(FrameError::Invalid(
            "the header uses a forbidden sample rate"
        ))
    );
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_a_reserved_channel_assignment_is_invalid_naming_it() {
    let mut bytes = mono_frame().to_bytes();
    bytes[3] |= 0xf0;

    assert_eq!(
        parse_frame_header(&bytes),
        Err(FrameError::Invalid(
            "the header uses a reserved channel assignment"
        ))
    );
}

// nornheim: SOFT-41
#[test]
fn frame_header_with_the_reserved_bit_depth_is_invalid_naming_it() {
    let mut bytes = mono_frame().to_bytes();
    bytes[3] |= 0x06;

    assert_eq!(
        parse_frame_header(&bytes),
        Err(FrameError::Invalid("the header uses a reserved bit depth"))
    );
}

// nornheim: SOFT-41
#[test]
fn frame_header_cut_short_asks_for_more_bytes() {
    let bytes = mono_frame().to_bytes();

    assert_eq!(parse_frame_header(&bytes[..5]), Err(FrameError::NeedMore));
}

// nornheim: SOFT-41
#[test]
fn bytes_that_do_not_start_with_the_sync_code_are_no_frame() {
    assert_eq!(
        parse_frame_header(&[0xff, 0xe8, 0x00, 0x00, 0x00, 0x00]),
        Err(FrameError::Invalid("no frame starts here"))
    );
}

// Subframes.

// nornheim: SOFT-41
#[test]
fn constant_subframe_decodes_to_its_value_for_the_whole_block() {
    let frame = Frame {
        coding: Coding::Constant,
        ..Frame::verbatim(0, 16, vec![vec![-1234; 16]])
    };

    assert_eq!(decode_frame(&frame), [vec![-1234; 16]]);
}

// nornheim: SOFT-41
#[test]
fn verbatim_subframe_decodes_to_its_samples() {
    let frame = mono_frame();

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn fixed_predictor_of_order_0_decodes_to_the_encoded_samples() {
    let frame = fixed(0);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn fixed_predictor_of_order_1_decodes_to_the_encoded_samples() {
    let frame = fixed(1);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn fixed_predictor_of_order_2_decodes_to_the_encoded_samples() {
    let frame = fixed(2);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn fixed_predictor_of_order_3_decodes_to_the_encoded_samples() {
    let frame = fixed(3);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn fixed_predictor_of_order_4_decodes_to_the_encoded_samples() {
    let frame = fixed(4);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn linear_predictor_of_order_1_decodes_to_the_encoded_samples() {
    let frame = linear(1);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn linear_predictor_of_order_8_decodes_to_the_encoded_samples() {
    let frame = linear(8);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn linear_predictor_of_order_32_decodes_to_the_encoded_samples() {
    let frame = linear(32);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn linear_predictor_with_negative_coefficients_of_15_bits_decodes_to_the_encoded_samples() {
    let frame = predicted(
        Coding::Linear {
            coefficients: vec![-16384, 16383],
            precision: 15,
            shift: 14,
            residual: Residual {
                partitions: Partition::Escaped(20),
                ..Residual::default()
            },
        },
        64,
        16,
    );

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn only_frame_with_a_predictor_of_the_forbidden_precision_fails_naming_it() {
    let frame = predicted(
        Coding::Linear {
            coefficients: vec![1],
            precision: 16,
            shift: 0,
            residual: Residual::default(),
        },
        64,
        16,
    );

    assert_eq!(
        decode_error(stream_of(&[frame])),
        "no frame can be read after sample 0: a predictor uses the forbidden coefficient precision"
    );
}

// nornheim: SOFT-41
#[test]
fn subframe_with_three_wasted_bits_decodes_to_its_samples_with_the_low_bits_restored() {
    let shifted: Vec<i64> = samples(3, 16, 13)
        .iter()
        .map(|sample| sample << 3)
        .collect();
    let frame = Frame {
        wasted_bits: 3,
        ..Frame::verbatim(0, 16, vec![shifted])
    };

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn only_frame_with_a_subframe_of_a_reserved_kind_fails_naming_it() {
    let frame = fixed(5);

    assert_eq!(
        decode_error(stream_of(&[frame])),
        "no frame can be read after sample 0: a subframe is of a reserved kind"
    );
}

// Residuals.

// nornheim: SOFT-41
#[test]
fn residual_with_four_bit_rice_parameters_decodes_to_the_encoded_samples() {
    let frame = with_residual(Residual {
        wide_parameters: false,
        partition_order: 0,
        partitions: Partition::Rice(14),
    });

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn residual_with_five_bit_rice_parameters_decodes_to_the_encoded_samples() {
    let frame = with_residual(Residual {
        wide_parameters: true,
        partition_order: 0,
        partitions: Partition::Rice(17),
    });

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn residual_with_rice_parameter_zero_decodes_to_the_encoded_samples() {
    let frame = with_residual(Residual {
        wide_parameters: false,
        partition_order: 0,
        partitions: Partition::Rice(0),
    });

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn residual_in_several_partitions_decodes_to_the_encoded_samples() {
    let frame = with_residual(Residual {
        wide_parameters: false,
        partition_order: 3,
        partitions: Partition::Rice(4),
    });

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn residual_with_one_sample_per_partition_decodes_to_the_encoded_samples() {
    // 64 samples in 64 partitions; with no warm-up samples the first
    // partition holds a sample too.
    let frame = predicted(
        Coding::Fixed {
            order: 0,
            residual: Residual {
                wide_parameters: false,
                partition_order: 6,
                partitions: Partition::Rice(6),
            },
        },
        64,
        16,
    );

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn residual_with_escaped_partitions_decodes_to_the_encoded_samples() {
    let frame = with_residual(Residual {
        wide_parameters: false,
        partition_order: 2,
        partitions: Partition::Escaped(9),
    });

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn residual_with_escaped_partitions_of_five_bit_parameters_decodes_to_the_encoded_samples() {
    let frame = with_residual(Residual {
        wide_parameters: true,
        partition_order: 1,
        partitions: Partition::Escaped(9),
    });

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn residual_escaped_with_zero_bits_decodes_to_the_prediction_alone() {
    // A ramp is predicted exactly by the second-order predictor, so every
    // residual is zero and takes no bits.
    let ramp: Vec<i64> = (0..64).map(|index| 100 + 3 * index).collect();
    let frame = Frame {
        coding: Coding::Fixed {
            order: 2,
            residual: Residual {
                wide_parameters: false,
                partition_order: 0,
                partitions: Partition::Escaped(0),
            },
        },
        ..Frame::verbatim(0, 16, vec![ramp])
    };

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn only_frame_with_a_residual_whose_partitions_do_not_divide_the_block_fails_naming_it() {
    let frame = predicted(
        Coding::Fixed {
            order: 0,
            residual: Residual {
                wide_parameters: false,
                partition_order: 2,
                partitions: Partition::Rice(6),
            },
        },
        // 62 is not a multiple of 4; the writer codes what divides evenly
        // and the decoder stops at the partition order.
        62,
        16,
    );

    assert_eq!(
        decode_error(stream_of(&[frame])),
        "no frame can be read after sample 0: a residual's partitions do not divide the block"
    );
}

// Stereo.

// nornheim: SOFT-41
#[test]
fn left_side_frame_decodes_to_the_left_and_right_channels() {
    let frame = stereo(Stereo::LeftSide, samples(1, 16, 16), samples(2, 16, 16), 16);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn side_right_frame_decodes_to_the_left_and_right_channels() {
    let frame = stereo(
        Stereo::SideRight,
        samples(1, 16, 16),
        samples(2, 16, 16),
        16,
    );

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn mid_side_frame_decodes_to_the_left_and_right_channels() {
    let frame = stereo(Stereo::MidSide, samples(1, 16, 16), samples(2, 16, 16), 16);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn mid_side_frame_with_an_odd_sum_decodes_to_the_left_and_right_channels() {
    let frame = stereo(Stereo::MidSide, vec![5; 16], vec![-2; 16], 16);

    assert_eq!(decode_frame(&frame), [vec![5; 16], vec![-2; 16]]);
}

// nornheim: SOFT-41
#[test]
fn left_side_frame_of_32_bits_with_a_33_bit_difference_decodes_to_both_extremes() {
    let left = vec![i64::from(i32::MAX); 16];
    let right = vec![i64::from(i32::MIN); 16];
    let frame = stereo(Stereo::LeftSide, left, right, 32);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn mid_side_frame_of_32_bits_at_opposite_extremes_decodes_to_both_extremes() {
    let left = vec![i64::from(i32::MIN); 16];
    let right = vec![i64::from(i32::MAX); 16];
    let frame = stereo(Stereo::MidSide, left, right, 32);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// Bit depths.

fn extremes(bits: u32) -> Frame {
    let (low, high) = (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1);
    let channel = [low, high, 0, -1, 1, low, high, 0].repeat(2);
    Frame::verbatim(0, bits, vec![channel])
}

// nornheim: SOFT-41
#[test]
fn samples_of_4_bits_decode_to_the_encoded_values() {
    let frame = extremes(4);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn samples_of_8_bits_decode_to_the_encoded_values() {
    let frame = extremes(8);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn samples_of_15_bits_decode_to_the_encoded_values() {
    let frame = extremes(15);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn samples_of_16_bits_decode_to_the_encoded_values() {
    let frame = extremes(16);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn samples_of_24_bits_decode_to_the_encoded_values() {
    let frame = extremes(24);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn samples_of_32_bits_decode_to_the_encoded_values() {
    let frame = extremes(32);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// nornheim: SOFT-41
#[test]
fn eight_channels_decode_each_to_its_own_samples() {
    let channels: Vec<Vec<i64>> = (0..8).map(|seed| samples(seed, 16, 16)).collect();
    let frame = Frame::verbatim(0, 16, channels);

    assert_eq!(decode_frame(&frame), frame.channels);
}

// Whole frames and streams.

// nornheim: SOFT-41
#[test]
fn only_frame_with_a_changed_sample_fails_by_its_checksum() {
    let frame = mono_frame();
    let mut stream = stream_of(std::slice::from_ref(&frame));
    let last_sample = stream.len() - 3;
    stream[last_sample] ^= 0x10;

    assert_eq!(
        decode_error(stream),
        "no frame can be read after sample 0: the frame checksum does not match"
    );
}

// nornheim: SOFT-41
#[test]
fn only_frame_whose_bit_depth_differs_from_the_stream_fails_naming_the_bit_depth() {
    let frame = Frame {
        state_bit_depth: true,
        ..Frame::verbatim(0, 24, vec![samples(1, 16, 24)])
    };
    let mut info = support::writer::StreamInfoFields::new(1, 16);
    info.total_samples = 16;

    assert_eq!(
        decode_error(support::writer::stream(&info, &[], &[frame])),
        "no frame can be read after sample 0: the frame's bit depth differs from the stream's"
    );
}

// nornheim: SOFT-41
#[test]
fn stream_of_three_frames_decodes_to_their_samples_in_order() {
    let frames: Vec<Frame> = (0..3)
        .map(|number| Frame::verbatim(number, 16, vec![samples(number, 16, 16)]))
        .collect();
    let expected: Vec<i64> = frames
        .iter()
        .flat_map(|frame| frame.channels[0].clone())
        .collect();

    assert_eq!(decode(stream_of(&frames)).unwrap(), [expected]);
}

// nornheim: SOFT-41
#[test]
fn stream_of_variable_block_sizes_decodes_to_its_samples_in_order() {
    let lengths = [16usize, 100, 37];
    let mut first_sample = 0;
    let frames: Vec<Frame> = lengths
        .iter()
        .map(|&length| {
            let frame = Frame {
                variable_block_size: true,
                number: first_sample,
                ..Frame::verbatim(0, 16, vec![samples(first_sample, length, 16)])
            };
            first_sample += length as u64;
            frame
        })
        .collect();
    let expected: Vec<i64> = frames
        .iter()
        .flat_map(|frame| frame.channels[0].clone())
        .collect();
    let mut info = support::writer::StreamInfoFields::new(1, 16);
    info.max_block_size = 100;

    assert_eq!(
        decode(support::writer::stream(&info, &[], &frames)).unwrap(),
        [expected]
    );
}

// nornheim: SOFT-41
#[test]
fn stream_with_a_stated_length_gives_exactly_that_many_samples() {
    // Two frames of 16 in a stream that states 20 samples: the last frame
    // is cut to the stated length.
    let frames = [
        Frame::verbatim(0, 16, vec![samples(1, 16, 16)]),
        Frame::verbatim(1, 16, vec![samples(2, 16, 16)]),
    ];
    let mut info = support::writer::StreamInfoFields::new(1, 16);
    info.total_samples = 20;

    let decoded = decode(support::writer::stream(&info, &[], &frames)).unwrap();

    assert_eq!(decoded[0].len(), 20);
}

// nornheim: SOFT-41
#[test]
fn stream_that_ends_before_its_stated_length_fails_naming_both_positions() {
    let frames = [Frame::verbatim(0, 16, vec![samples(1, 16, 16)])];
    let mut info = support::writer::StreamInfoFields::new(1, 16);
    info.total_samples = 48;

    assert_eq!(
        decode_error(support::writer::stream(&info, &[], &frames)),
        "the file ends at sample 16 of 48"
    );
}

// nornheim: SOFT-41
#[test]
fn stream_cut_inside_its_last_frame_fails_naming_where_the_audio_stops() {
    let frames = [
        Frame::verbatim(0, 16, vec![samples(1, 16, 16)]),
        Frame::verbatim(1, 16, vec![samples(2, 16, 16)]),
    ];
    let mut stream = stream_of(&frames);
    stream.truncate(stream.len() - 10);

    assert_eq!(
        decode_error(stream),
        "no frame can be read after sample 16: the file ends inside a frame"
    );
}
