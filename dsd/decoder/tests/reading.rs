//! The DSF file: what is recognised, what its headers say, what is refused
//! and why, its tag, and that the bits of each channel are read in order.

mod support;

use std::io::Cursor;

use softaux_dsd::{Dsf, Error, Info, Rate, Tag, probe};
use softaux_dsd_testing::{Bits, File, id3_title, modulate, sine};

use support::*;

/// A short file of two channels of silence.
fn short() -> File {
    File::new(DSD64, vec![silence(8000), silence(8000)], Bits::LowestFirst)
}

/// Why a file is not opened for playing.
fn refusal(file: &File) -> String {
    match Dsf::open(Cursor::new(file.bytes()), false, Rate::Twice) {
        Ok(_) => "the file was opened".into(),
        Err(Error::Unsupported(reason)) => format!("unsupported: {reason}"),
        Err(Error::Invalid(reason)) => format!("invalid: {reason}"),
        Err(Error::Io(error)) => format!("reading failed: {error}"),
    }
}

// nornheim: SOFT-111
#[test]
fn file_that_begins_with_the_dsd_header_and_its_size_probes_as_dsf() {
    let file = short().bytes();

    assert!(probe(&mut Cursor::new(&file)).unwrap());
}

// nornheim: SOFT-111
#[test]
fn file_that_begins_as_flac_probes_as_not_dsf() {
    let file = b"fLaC\0\0\0\x22 and what follows".to_vec();

    assert!(!probe(&mut Cursor::new(&file)).unwrap());
}

// nornheim: SOFT-111
#[test]
fn file_whose_dsd_header_states_another_size_than_28_probes_as_not_dsf() {
    let mut file = short().bytes();
    file[4] = 30;

    assert!(!probe(&mut Cursor::new(&file)).unwrap());
}

// nornheim: SOFT-111
#[test]
fn file_of_two_channels_of_dsd64_reports_them_with_its_length_in_frames() {
    let file = short().bytes();

    let info = open(&file, Rate::Twice).info();

    assert_eq!(
        info,
        Info {
            sample_rate: 88_200,
            channels: 2,
            frames: 250,
            dsd_rate: 2_822_400,
            four_with_low: false,
        }
    );
}

// nornheim: SOFT-111, SOFT-112
#[test]
fn file_whose_samples_end_inside_a_frame_is_as_long_as_the_frames_they_reach_into() {
    // 8001 samples at 32 to a frame: 250 frames and one sample more.
    let file = File::new(DSD64, vec![silence(8001)], Bits::LowestFirst).bytes();

    assert_eq!(open(&file, Rate::Twice).info().frames, 251);
}

// nornheim: SOFT-111, SOFT-112
#[test]
fn file_played_to_its_end_gives_as_many_frames_as_it_reports() {
    let file = File::new(DSD64, vec![silence(8001)], Bits::LowestFirst).bytes();

    assert_eq!(played(&file, Rate::Twice).len(), 251);
}

// nornheim: SOFT-111
#[test]
fn file_with_the_four_channels_that_include_low_frequency_reports_that_layout() {
    let mut file = File::new(DSD64, vec![silence(800); 4], Bits::LowestFirst);
    file.channel_type = 5;

    assert!(open(&file.bytes(), Rate::Twice).info().four_with_low);
}

// nornheim: SOFT-111
#[test]
fn file_of_format_version_2_is_refused_naming_the_version() {
    let mut file = short();
    file.version = 2;

    assert_eq!(
        refusal(&file),
        "unsupported: version 2 of the DSF format; this decoder reads version 1"
    );
}

// nornheim: SOFT-111
#[test]
fn file_whose_audio_is_not_plain_dsd_is_refused_naming_its_format() {
    let mut file = short();
    file.format_id = 1;

    assert_eq!(
        refusal(&file),
        "unsupported: audio in format 1; this decoder reads plain DSD, which is format 0"
    );
}

// nornheim: SOFT-111
#[test]
fn file_with_blocks_of_another_size_than_4096_is_refused_naming_the_size() {
    let mut file = short();
    file.block_size = 8192;

    assert_eq!(
        refusal(&file),
        "unsupported: blocks of 8192 bytes; a DSF file has blocks of 4096"
    );
}

// nornheim: SOFT-111
#[test]
fn file_that_states_no_channels_is_refused_naming_the_count() {
    let mut file = short();
    file.channel_count = 0;

    assert_eq!(
        refusal(&file),
        "unsupported: 0 channels; a DSF file has from 1 to 6"
    );
}

// nornheim: SOFT-111
#[test]
fn file_that_states_seven_channels_is_refused_naming_the_count() {
    let mut file = short();
    file.channel_count = 7;

    assert_eq!(
        refusal(&file),
        "unsupported: 7 channels; a DSF file has from 1 to 6"
    );
}

// nornheim: SOFT-111
#[test]
fn file_at_a_rate_that_is_not_a_dsd_rate_is_refused_naming_the_rate() {
    let mut file = short();
    file.rate = 3_072_000;

    assert_eq!(
        refusal(&file),
        "unsupported: DSD at 3072000 bits a second; this decoder plays 64, 128, 256 and 512 times 44100"
    );
}

// nornheim: SOFT-111
#[test]
fn file_whose_bits_per_sample_is_neither_1_nor_8_is_refused_naming_it() {
    let mut file = short();
    file.bits_per_sample = 16;

    assert_eq!(
        refusal(&file),
        "invalid: 16 bits per sample, which says the order of the bits and is 1 or 8"
    );
}

// nornheim: SOFT-111
#[test]
fn file_that_states_more_samples_than_it_holds_is_refused_naming_both() {
    let mut file = short();
    // One block of each channel is there: 8192 bytes. These are 5000 bytes
    // in each channel: a block of each, a second of the first, and 904
    // bytes of the second of the second channel.
    file.sample_count = 40_000;

    assert_eq!(
        refusal(&file),
        "invalid: the file holds 8192 bytes of audio, and its 40000 samples in 2 channels need 13192"
    );
}

// nornheim: SOFT-111
#[test]
fn file_whose_header_places_the_tag_beyond_its_end_is_refused_naming_both() {
    let mut bytes = short().bytes();
    bytes[20..28].copy_from_slice(&1_000_000_u64.to_le_bytes());

    let refused = Dsf::open(Cursor::new(bytes), true, Rate::Twice)
        .err()
        .unwrap();

    assert_eq!(
        refused.to_string(),
        "the header places the tag at byte 1000000, in a file of 8284 bytes"
    );
}

// nornheim: SOFT-111
#[test]
fn file_that_is_not_dsf_is_refused_as_not_beginning_with_the_header() {
    let refused = Dsf::open(Cursor::new(b"RIFF....WAVE".to_vec()), true, Rate::Twice)
        .err()
        .unwrap();

    assert_eq!(
        refused.to_string(),
        "the file does not begin with the header of a DSF file"
    );
}

// nornheim: SOFT-111
#[test]
fn title_in_the_tag_at_the_end_of_the_file_is_read_as_the_title() {
    let mut file = short();
    file.tag = Some(id3_title("Blue"));

    let opened = Dsf::open(Cursor::new(file.bytes()), true, Rate::Twice).unwrap();

    assert_eq!(
        opened.tags(),
        [Tag {
            key: "title".into(),
            value: "Blue".into()
        }]
    );
}

// nornheim: SOFT-111
#[test]
fn file_whose_header_names_no_tag_has_an_empty_list_of_tags() {
    let opened = Dsf::open(Cursor::new(short().bytes()), true, Rate::Twice).unwrap();

    assert_eq!(opened.tags(), []);
}

// nornheim: SOFT-111
#[test]
fn file_opened_for_its_tags_is_read_at_its_first_92_bytes_and_at_its_tag() {
    let mut file = short();
    file.tag = Some(id3_title("Blue"));
    let tag_length = id3_title("Blue").len() as u64;
    let (watched, reads) = Watched::new(file.bytes());

    Dsf::open(watched, true, Rate::Twice).unwrap();

    // The audio is 8192 bytes, between the two.
    assert_eq!(*reads.borrow(), [(0, 92), (92 + 8192, tag_length)]);
}

// nornheim: SOFT-111
#[test]
fn file_with_the_highest_bit_first_plays_the_same_as_with_the_lowest_first() {
    let bits = modulate(sine(DSD64, 1000.0, 0.5, 60_000));
    let lowest = File::new(DSD64, vec![bits.clone()], Bits::LowestFirst).bytes();
    let highest = File::new(DSD64, vec![bits], Bits::HighestFirst).bytes();

    assert_eq!(played(&highest, Rate::Twice), played(&lowest, Rate::Twice));
}

// nornheim: SOFT-111
#[test]
fn each_channel_plays_the_tone_that_is_in_it() {
    // A tenth of a second, which is a whole number of turns of both.
    let samples = u64::from(DSD64) / 10;
    let file = File::new(
        DSD64,
        vec![
            modulate(sine(DSD64, 1000.0, 0.5, samples)),
            modulate(sine(DSD64, 3000.0, 0.25, samples)),
        ],
        Bits::LowestFirst,
    )
    .bytes();

    let audio = played(&file, Rate::Twice);

    let levels = [
        level(&channel(&audio, 2, 0), 88_200, 1000.0),
        level(&channel(&audio, 2, 1), 88_200, 3000.0),
    ];
    assert!(
        (levels[0] - 0.5).abs() < 0.005 && (levels[1] - 0.25).abs() < 0.005,
        "the tones are at {levels:?}"
    );
}

// nornheim: SOFT-111, SOFT-112
#[test]
fn burst_in_the_second_block_comes_out_at_its_sample_divided_by_the_rate_lowering() {
    // A block is 32768 samples. The burst is eight bits around sample
    // 48000, which is frame 1500.
    let file = click_file(80_000, 48_000 - 4, 8).bytes();

    let audio = played(&file, Rate::Twice);

    assert_eq!(peak(&audio), 1500);
}

// nornheim: SOFT-111
#[test]
fn samples_that_end_inside_a_byte_are_followed_by_silence_and_not_by_the_padding() {
    // Silence cut off four samples into a byte. The file fills the byte,
    // and the block, with zero bits, which are not silence in DSD.
    let file = File::new(DSD64, vec![silence(8004)], Bits::LowestFirst).bytes();

    let audio = played(&file, Rate::Twice);

    assert_eq!(audio, vec![0.0; 251]);
}
