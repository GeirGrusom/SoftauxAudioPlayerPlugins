//! Whether a file is a WAV file, what its format chunk says of it, and the
//! files that are refused.

mod support;

use std::io::Cursor;

use softaux_wav::{Info, probe};
use softaux_wav_testing::{EXTENSIBLE, File, FormatChunk, PCM, chunk, whole};

use support::*;

/// Ten frames of 16-bit stereo at 44.1 kHz.
fn stereo() -> File {
    File::pcm(2, 44_100, 16, whole(&[0; 20], 2))
}

fn probed(file: &[u8]) -> bool {
    probe(&mut Cursor::new(file)).unwrap()
}

// nornheim: SOFT-133/AC1
#[test]
fn probe_of_a_file_that_begins_as_riff_of_the_kind_wave_answers_yes() {
    assert!(probed(&stereo().bytes()));
}

// nornheim: SOFT-133/AC1
#[test]
fn probe_of_a_riff_file_of_another_kind_answers_no() {
    let mut file = stereo().bytes();
    file[8..12].copy_from_slice(b"AVI ");

    assert!(!probed(&file));
}

// nornheim: SOFT-133/AC1
#[test]
fn probe_of_a_file_for_more_than_4_gb_answers_no() {
    let mut file = stereo().bytes();
    file[..4].copy_from_slice(b"RF64");

    assert!(!probed(&file));
}

// nornheim: SOFT-133/AC1
#[test]
fn probe_of_a_file_shorter_than_a_wav_files_start_answers_no() {
    assert!(!probed(b"RIFF\0\0\0\0WAV"));
}

// nornheim: SOFT-133/AC2
#[test]
fn plain_header_gives_the_rate_channels_bits_length_and_bit_rate() {
    let file = stereo().bytes();

    assert_eq!(
        open(&file).info(),
        Info {
            sample_rate: 44_100,
            channels: 2,
            frames: 10,
            bits: 16,
            float: false,
            bit_rate: 1_411_200,
        }
    );
}

// nornheim: SOFT-133/AC2
#[test]
fn extensible_header_gives_the_rate_channels_bits_length_and_bit_rate() {
    let file = File::extensible(PCM, 6, 96_000, 24, 24, whole(&[0; 30], 3)).bytes();

    assert_eq!(
        open(&file).info(),
        Info {
            sample_rate: 96_000,
            channels: 6,
            frames: 5,
            bits: 24,
            float: false,
            bit_rate: 13_824_000,
        }
    );
}

// nornheim: SOFT-133/AC2
#[test]
fn float_file_is_reported_as_float() {
    let file = File::float(1, 48_000, 32, vec![0; 16]).bytes();

    assert!(open(&file).info().float);
}

// nornheim: SOFT-133/AC3
#[test]
fn twenty_bits_stored_in_three_bytes_are_reported_as_20_bits() {
    let file = File::extensible(PCM, 2, 48_000, 24, 20, whole(&[0; 4], 3)).bytes();

    assert_eq!(open(&file).info().bits, 20);
}

// nornheim: SOFT-133/AC3
#[test]
fn twenty_bits_under_the_plain_header_are_stored_in_three_bytes() {
    let file = File::pcm(2, 48_000, 20, whole(&[0; 12], 3)).bytes();

    assert_eq!(open(&file).info().frames, 6);
}

// nornheim: SOFT-133/AC3
#[test]
fn extensible_header_that_names_no_bits_in_use_reports_the_bits_stored() {
    let file = File::extensible(PCM, 2, 48_000, 24, 0, whole(&[0; 4], 3)).bytes();

    assert_eq!(open(&file).info().bits, 24);
}

// nornheim: SOFT-133/AC4
#[test]
fn unknown_chunk_before_the_audio_is_passed_over() {
    let mut file = File::pcm(1, 8000, 16, whole(&[100, 200, 300], 2));
    file.before.push((*b"junk", vec![7; 28]));

    assert_eq!(
        played(&file.bytes()),
        [100.0 / 32_768.0, 200.0 / 32_768.0, 300.0 / 32_768.0]
    );
}

// nornheim: SOFT-133/AC4
#[test]
fn chunk_of_odd_length_before_the_audio_is_passed_over_with_the_byte_after_it() {
    let mut file = File::pcm(1, 8000, 16, whole(&[100, 200, 300], 2));
    file.before.push((*b"junk", vec![7; 27]));

    assert_eq!(
        played(&file.bytes()),
        [100.0 / 32_768.0, 200.0 / 32_768.0, 300.0 / 32_768.0]
    );
}

// nornheim: SOFT-133/AC4
#[test]
fn format_chunk_longer_than_the_format_is_read_for_the_format_it_begins_with() {
    // Some programs write two bytes more: the length of an extension that
    // is not there.
    let mut file = stereo().bytes();
    file[16..20].copy_from_slice(&18_u32.to_le_bytes());
    file.splice(36..36, [0, 0]);

    assert_eq!(open(&file).info().frames, 10);
}

// nornheim: SOFT-133/AC5
#[test]
fn file_holding_mp3_is_refused_as_unsupported_naming_mp3() {
    let file = File::plain(0x55, 2, 44_100, 0, vec![0; 64]).bytes();

    assert_eq!(
        unsupported(&file),
        "the file holds MP3, and only uncompressed audio is played"
    );
}

// nornheim: SOFT-133/AC5
#[test]
fn file_holding_adpcm_is_refused_as_unsupported_naming_adpcm() {
    let mut file = File::plain(2, 2, 44_100, 4, vec![0; 64]);
    file.block_align = 2048;

    assert_eq!(
        unsupported(&file.bytes()),
        "the file holds Microsoft ADPCM, and only uncompressed audio is played"
    );
}

// nornheim: SOFT-133/AC5
#[test]
fn file_holding_a_law_is_refused_as_unsupported_naming_a_law() {
    let file = File::plain(6, 1, 8000, 8, vec![0; 64]).bytes();

    assert_eq!(
        unsupported(&file),
        "the file holds A-law, and only uncompressed audio is played"
    );
}

// nornheim: SOFT-133/AC5
#[test]
fn file_in_a_format_without_a_name_here_is_refused_naming_its_number() {
    let file = File::plain(0x1234, 2, 44_100, 16, vec![0; 64]).bytes();

    assert_eq!(
        unsupported(&file),
        "the file holds audio in format 0x1234, and only uncompressed audio is played"
    );
}

// nornheim: SOFT-133/AC5
#[test]
fn extensible_header_naming_a_compressed_format_is_refused_naming_it() {
    let file = File::extensible(0x2001, 6, 48_000, 16, 16, vec![0; 64]).bytes();

    assert_eq!(
        unsupported(&file),
        "the file holds DTS, and only uncompressed audio is played"
    );
}

// nornheim: SOFT-133/AC5
#[test]
fn extensible_header_naming_a_format_without_a_number_is_refused_with_the_name() {
    let mut file = File::extensible(PCM, 2, 48_000, 16, 16, vec![0; 64]);
    file.extension.as_mut().unwrap().sub_format = [0xAB; 16];

    assert_eq!(
        unsupported(&file.bytes()),
        "the file holds audio in a format named abababababababababababababababab, \
         and only uncompressed audio is played"
    );
}

// nornheim: SOFT-133/AC5
#[test]
fn file_of_nine_channels_is_refused_as_unsupported_naming_the_count() {
    let file = File::extensible(PCM, 9, 48_000, 16, 16, vec![0; 36]).bytes();

    assert_eq!(
        unsupported(&file),
        "the file has 9 channels, and up to 8 are played"
    );
}

// nornheim: SOFT-133/AC5
#[test]
fn float_of_16_bits_is_refused_as_unsupported_naming_the_bits() {
    let file = File::float(1, 48_000, 16, vec![0; 16]).bytes();

    assert_eq!(
        unsupported(&file),
        "the file holds float of 16 bits, and float of 32 and 64 bits is played"
    );
}

// nornheim: SOFT-133/AC5
#[test]
fn whole_numbers_of_40_bits_are_refused_as_unsupported_naming_the_bits() {
    let file = File::pcm(1, 48_000, 40, vec![0; 20]).bytes();

    assert_eq!(
        unsupported(&file),
        "the file holds samples of 40 bits, and up to 32 are played"
    );
}

// nornheim: SOFT-133/AC6
#[test]
fn audio_before_its_format_is_refused_as_invalid_saying_so() {
    let mut file = stereo();
    file.format_chunk = FormatChunk::AfterAudio;

    assert_eq!(
        invalid(&file.bytes()),
        "the file's audio comes before its format"
    );
}

// nornheim: SOFT-133/AC6
#[test]
fn file_with_no_chunks_is_refused_as_invalid_for_having_no_format() {
    assert_eq!(invalid(b"RIFF\x04\0\0\0WAVE"), "the file has no format");
}

// nornheim: SOFT-133/AC6
#[test]
fn file_with_a_format_and_no_audio_chunk_is_refused_as_invalid_for_having_no_audio() {
    let mut file = b"RIFF\0\0\0\0WAVE".to_vec();
    file.extend(&stereo().bytes()[12..36]);

    assert_eq!(invalid(&file), "the file has no audio");
}

// nornheim: SOFT-133/AC6
#[test]
fn file_of_no_channels_is_refused_as_invalid_saying_so() {
    let file = File::pcm(0, 44_100, 16, vec![0; 8]).bytes();

    assert_eq!(invalid(&file), "the file says it has no channels");
}

// nornheim: SOFT-133/AC6
#[test]
fn sample_rate_of_zero_is_refused_as_invalid_saying_so() {
    let file = File::pcm(2, 0, 16, vec![0; 8]).bytes();

    assert_eq!(invalid(&file), "the file says its sample rate is 0");
}

// nornheim: SOFT-133/AC6
#[test]
fn samples_of_zero_bits_are_refused_as_invalid_saying_so() {
    let file = File::pcm(2, 44_100, 0, vec![0; 8]).bytes();

    assert_eq!(invalid(&file), "the file says its samples are of 0 bits");
}

// nornheim: SOFT-133/AC6
#[test]
fn frame_size_that_does_not_match_the_channels_and_bits_is_refused_naming_both_sizes() {
    let mut file = stereo();
    file.block_align = 6;

    assert_eq!(
        invalid(&file.bytes()),
        "the file says a frame is 6 bytes, and 2 channels of 16 bits are 4"
    );
}

// nornheim: SOFT-133/AC6
#[test]
fn format_chunk_shorter_than_the_format_is_refused_naming_its_length() {
    let mut file = b"RIFF\0\0\0\0WAVE".to_vec();
    file.extend(chunk(b"fmt ", &[1, 0, 2, 0, 0x44, 0xAC, 0, 0]));
    file.extend(chunk(b"data", &[0; 8]));

    assert_eq!(
        invalid(&file),
        "the format chunk is 8 bytes, and the format takes 16"
    );
}

// nornheim: SOFT-133/AC6
#[test]
fn extensible_format_chunk_without_its_extension_is_refused_naming_its_length() {
    let file = File::plain(EXTENSIBLE, 2, 44_100, 16, vec![0; 8]).bytes();

    assert_eq!(
        invalid(&file),
        "the format chunk is 16 bytes, and the extensible format takes 40"
    );
}

// nornheim: SOFT-133/AC6
#[test]
fn file_that_is_not_a_wav_file_is_refused_as_invalid_saying_so() {
    assert_eq!(
        invalid(b"fLaC\0\0\0\x22 and so on"),
        "the file is not a WAV file"
    );
}
