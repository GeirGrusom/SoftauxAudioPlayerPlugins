//! The decoder against files it did not write: the IETF FLAC decoder test
//! files, and the reference decoder's output for them.
//!
//! These tests need the files, which are fetched and not committed, so they
//! are ignored unless asked for:
//!
//! ```text
//! ci/fetch-test-files.sh
//! cargo test -- --include-ignored
//! ```

mod support;

use std::fs::File;
use std::path::Path;
use std::process::Command;

use softaux_flac::Reader;
use support::files::{append_rest, decoded_md5, stated_md5, test_file};

const NEEDS_FILES: &str = "the test files are missing: run ci/fetch-test-files.sh";

/// How many files the suite's `subset` directory holds.
const STANDARD_FILES: u32 = 64;

fn file(directory: &str, number: u32) -> std::path::PathBuf {
    test_file(directory, number).expect(NEEDS_FILES)
}

/// What decoding the whole file comes to: `matches` when the audio has the
/// MD5 the file states, `differs` when it has another, or the error.
fn outcome(directory: &str, number: u32) -> String {
    let path = file(directory, number);
    match decoded_md5(&path) {
        Ok(md5) if md5 == stated_md5(&path) => "matches".into(),
        Ok(_) => "differs".into(),
        Err(error) => error.to_string(),
    }
}

/// All the audio of a file as the reference decoder writes it raw:
/// interleaved, little-endian, signed.
fn decoded_bytes(path: &Path) -> Vec<u8> {
    let mut reader = Reader::open(File::open(path).unwrap()).unwrap();
    let mut audio = Vec::new();
    append_rest(&mut reader, &mut audio).unwrap();
    audio
}

fn reference_bytes(path: &Path) -> Vec<u8> {
    let output = Command::new("flac")
        .args(["--decode", "--silent", "--stdout", "--force-raw-format"])
        .args(["--endian=little", "--sign=signed"])
        .arg(path)
        .output()
        .expect("running the flac program, which must be installed");
    assert!(
        output.status.success(),
        "flac failed on {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

// The standard files: what every decoder must play.

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn every_standard_file_decodes_to_audio_with_the_md5_it_states() {
    let outcomes: Vec<(u32, String)> = (1..=STANDARD_FILES)
        .map(|number| (number, outcome("subset", number)))
        .filter(|(_, outcome)| outcome != "matches")
        .collect();

    assert_eq!(outcomes, []);
}

// The reference decoder writes raw samples only for bit depths of whole
// bytes, so the files of 12 and 20 bits are left to the MD5 test above.
// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/ and the flac program"]
fn every_standard_file_of_a_whole_byte_bit_depth_decodes_to_the_reference_decoders_samples() {
    let differing: Vec<u32> = (1..=STANDARD_FILES)
        .filter(|&number| {
            let path = file("subset", number);
            let bits = Reader::open(File::open(&path).unwrap())
                .unwrap()
                .metadata()
                .stream_info
                .bits_per_sample;
            bits.is_multiple_of(8) && decoded_bytes(&path) != reference_bytes(&path)
        })
        .collect();

    assert_eq!(differing, [0u32; 0]);
}

// nornheim: SOFT-43
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn seek_into_every_standard_file_gives_the_audio_from_that_sample_on() {
    let differing: Vec<u32> = (1..=STANDARD_FILES)
        .filter(|&number| {
            let path = file("subset", number);
            let whole = decoded_bytes(&path);
            let mut reader = Reader::open(File::open(&path).unwrap()).unwrap();
            let info = &reader.metadata().stream_info;
            let frame_bytes = (info.channels * info.bits_per_sample.div_ceil(8)) as usize;
            // A little over a third of the way in, and not on a round number.
            let sample = (whole.len() / frame_bytes) as u64 * 37 / 100 + 1;

            let reached = reader.seek(sample).unwrap();
            let mut after = Vec::new();
            append_rest(&mut reader, &mut after).unwrap();
            reached != sample || after != whole[sample as usize * frame_bytes..]
        })
        .collect();

    assert_eq!(differing, [0u32; 0]);
}

// The uncommon files: valid FLAC that a decoder need not play.

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_whose_sample_rate_changes_plays_up_to_the_change_and_fails_naming_the_sample_rate() {
    assert_eq!(
        outcome("uncommon", 1),
        "no frame can be read after sample 163840: the frame's sample rate differs from the stream's"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_whose_channel_count_grows_plays_up_to_the_change_and_fails_naming_the_channel_count() {
    assert_eq!(
        outcome("uncommon", 2),
        "no frame can be read after sample 147456: the frame's channel count differs from the stream's"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_whose_channel_count_shrinks_plays_up_to_the_change_and_fails_naming_the_channel_count() {
    assert_eq!(
        outcome("uncommon", 3),
        "no frame can be read after sample 180224: the frame's channel count differs from the stream's"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_whose_bit_depth_changes_plays_up_to_the_change_and_fails_naming_the_bit_depth() {
    assert_eq!(
        outcome("uncommon", 4),
        "no frame can be read after sample 139264: the frame's bit depth differs from the stream's"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_of_32_bits_decodes_to_audio_with_the_md5_it_states() {
    assert_eq!(outcome("uncommon", 5), "matches");
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_at_768_khz_decodes_to_audio_with_the_md5_it_states() {
    assert_eq!(outcome("uncommon", 6), "matches");
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_of_15_bits_decodes_to_audio_with_the_md5_it_states() {
    assert_eq!(outcome("uncommon", 7), "matches");
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_with_blocks_of_65535_samples_decodes_to_audio_with_the_md5_it_states() {
    assert_eq!(outcome("uncommon", 8), "matches");
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_with_rice_partition_order_15_decodes_to_audio_with_the_md5_it_states() {
    assert_eq!(outcome("uncommon", 9), "matches");
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_that_starts_at_a_frame_without_the_marker_is_refused_as_not_flac() {
    assert_eq!(outcome("uncommon", 10), "not a FLAC stream");
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_that_starts_with_other_data_is_refused_as_not_flac() {
    assert_eq!(outcome("uncommon", 11), "not a FLAC stream");
}

// The faulty files: each breaks the format in one way.

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_with_a_wrong_maximum_block_size_decodes_to_audio_with_the_md5_it_states() {
    assert_eq!(outcome("faulty", 1), "matches");
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_with_a_wrong_maximum_frame_size_decodes_to_audio_with_the_md5_it_states() {
    assert_eq!(outcome("faulty", 2), "matches");
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_whose_frames_have_another_bit_depth_than_it_states_fails_naming_the_bit_depth() {
    assert_eq!(
        outcome("faulty", 3),
        "no frame can be read after sample 0: the frame's bit depth differs from the stream's"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_whose_frames_have_another_channel_count_than_it_states_fails_naming_the_count() {
    assert_eq!(
        outcome("faulty", 4),
        "no frame can be read after sample 0: the frame's channel count differs from the stream's"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_that_states_fewer_samples_than_it_holds_decodes_to_the_stated_number() {
    let path = file("faulty", 5);
    let bytes_per_sample = 2;

    assert_eq!(decoded_bytes(&path).len() / bytes_per_sample, 39_842);
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_without_stream_information_is_refused_naming_its_first_block() {
    assert_eq!(
        outcome("faulty", 6),
        "the first metadata block is VORBIS_COMMENT, not STREAMINFO"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_with_blocks_before_its_stream_information_is_refused_naming_its_first_block() {
    assert_eq!(
        outcome("faulty", 7),
        "the first metadata block is VORBIS_COMMENT, not STREAMINFO"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_with_blocks_of_65536_samples_is_refused_naming_the_block_size() {
    assert_eq!(
        outcome("faulty", 8),
        "STREAMINFO gives a minimum block size of 0, which is below 16"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_with_blocks_of_one_sample_is_refused_naming_the_block_size() {
    assert_eq!(
        outcome("faulty", 9),
        "STREAMINFO gives a minimum block size of 1, which is below 16"
    );
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_whose_comment_block_states_too_many_comments_gives_the_one_it_holds() {
    let reader = Reader::open(File::open(file("faulty", 10)).unwrap()).unwrap();

    assert_eq!(reader.metadata().comments.len(), 1);
}

// nornheim: SOFT-42
#[test]
#[ignore = "needs test-files/, fetched by ci/fetch-test-files.sh"]
fn file_with_a_wrong_block_length_is_refused_naming_the_block_it_runs_into() {
    assert_eq!(
        outcome("faulty", 11),
        "the unknown block declares 16777215 bytes, and the file has 53707 left"
    );
}
