//! The decoder against audio it did not make: an established decoder's
//! output for the committed files, and the reference audio of the MPEG
//! conformance streams.
//!
//! These tests need the `mpg123` program or the fetched streams, so they
//! are ignored unless asked for:
//!
//! ```text
//! ci/fetch-mp3-test-files.sh
//! cargo test -- --include-ignored
//! ```

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use support::{committed, decoded, most_apart, open, rms_apart};

/// What the standard allows a fully accurate decoder to differ from the
/// reference by, with full scale as 1: as a root mean square, and in any
/// one sample.
const RMS_ALLOWED: f64 = 1.0 / 32768.0 / 3.464_101_615_137_754_6;
const MOST_ALLOWED: f32 = 1.0 / 16384.0;

const COMMITTED: [&str; 6] = [
    "tones-44100-stereo-vbr.mp3",
    "tones-44100-stereo-cbr-bare.mp3",
    "tones-48000-joint-cbr.mp3",
    "tones-22050-mono-vbr.mp3",
    "tones-11025-mono-vbr.mp3",
    "click-44100-mono-vbr.mp3",
];

/// The conformance streams for Layer III that every decoder must play, for
/// MPEG-1 and MPEG-2. Between them they have every bit rate, the three
/// sample rates of each, mono and every kind of stereo, and long, short
/// and mixed blocks.
const STREAMS: [&str; 16] = [
    "l3-compl",
    "l3-he_32khz",
    "l3-he_44khz",
    "l3-he_48khz",
    "l3-hecommon",
    "l3-si",
    "l3-si_block",
    "l3-si_huff",
    "l3-sin1k0db",
    "l3-test45",
    "l3-test46",
    "M2L3_bitrate_16_all",
    "M2L3_bitrate_22_all",
    "M2L3_bitrate_24_all",
    "M2L3_compl24",
    "M2L3_noise",
];

/// The whole file as `mpg123` decodes it, which cuts what the encoder
/// added as this decoder does.
fn by_mpg123(path: &Path) -> Vec<f32> {
    let output = Command::new("mpg123")
        .args(["--quiet", "--encoding", "f32", "--stdout"])
        .arg(path)
        .output()
        .expect("running the mpg123 program, which must be installed");
    assert!(
        output.status.success(),
        "mpg123 failed on {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    output
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&bytes| f32::from_le_bytes(bytes))
        .collect()
}

fn stream(name: &str, extension: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../mp3-test-files")
        .join(format!("{name}.{extension}"));
    assert!(
        path.exists(),
        "the test files are missing: run ci/fetch-mp3-test-files.sh"
    );
    path
}

/// A value as the 16 bits the reference audio is stored in.
fn in_16_bits(value: f32) -> i32 {
    (value * 32768.0).round().clamp(-32768.0, 32767.0) as i32
}

/// How many steps of 16 bits the decoded stream is from its reference
/// audio at most, over the length both have. The reference decoder leaves
/// out the last MP3 frame of some streams.
fn steps_from_its_reference(name: &str) -> i32 {
    let mut file = open(&stream(name, "bit"), false);
    let mut audio = Vec::new();
    let mut piece = [0.0; 4096];
    // One stream ends in bytes that are no frame of it, which is reported
    // after its audio.
    while let Ok(read @ 1..) = file.read(&mut piece) {
        audio.extend_from_slice(&piece[..read]);
    }
    let reference = std::fs::read(stream(name, "pcm")).unwrap();
    let reference = reference
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&bytes| i32::from(i16::from_le_bytes(bytes)));
    assert!(audio.len() >= reference.len(), "{name} decoded short");
    audio
        .iter()
        .zip(reference)
        .map(|(&ours, reference)| (in_16_bits(ours) - reference).abs())
        .max()
        .unwrap_or(0)
}

// nornheim: SOFT-98
#[test]
#[ignore = "needs the mpg123 program"]
fn committed_files_decode_to_within_the_standard_s_root_mean_square_of_mpg123_s_audio() {
    let beyond: Vec<&str> = COMMITTED
        .into_iter()
        .filter(|name| {
            let path = committed(name);
            rms_apart(&decoded(&path), &by_mpg123(&path)) >= RMS_ALLOWED
        })
        .collect();
    assert_eq!(beyond, [] as [&str; 0]);
}

// nornheim: SOFT-98
#[test]
#[ignore = "needs the mpg123 program"]
fn committed_files_decode_to_within_the_standard_s_largest_difference_of_mpg123_s_audio() {
    let beyond: Vec<&str> = COMMITTED
        .into_iter()
        .filter(|name| {
            let path = committed(name);
            most_apart(&decoded(&path), &by_mpg123(&path)) > MOST_ALLOWED
        })
        .collect();
    assert_eq!(beyond, [] as [&str; 0]);
}

// nornheim: SOFT-98
#[test]
#[ignore = "needs mp3-test-files/, fetched by ci/fetch-mp3-test-files.sh"]
fn every_conformance_stream_decodes_to_within_one_step_of_16_bits_of_its_reference_audio() {
    let beyond: Vec<(&str, i32)> = STREAMS
        .into_iter()
        .map(|name| (name, steps_from_its_reference(name)))
        .filter(|&(_, steps)| steps > 1)
        .collect();
    assert_eq!(beyond, []);
}

// nornheim: SOFT-101
#[test]
#[ignore = "needs mp3-test-files/, fetched by ci/fetch-mp3-test-files.sh"]
fn stream_that_goes_between_mono_and_stereo_plays_every_frame_in_its_first_frame_s_channels() {
    // 128 MP3 frames, which begin in mono: the reference audio, in which a
    // stereo frame takes twice the room, is 262,656 values for them.
    let audio = decoded(&stream("l3-he_mode", "bit"));
    assert_eq!(audio.len(), 128 * 1152);
}
