//! The committed files against another decoder: the `ffmpeg` program with
//! the reference Opus decoder, libopus, in it.

mod support;

use std::path::Path;
use std::process::Command;

use support::files::{decode, file};

/// What ffmpeg decodes a file of `tests/files` to: its channels in turn,
/// in the order of WAV, which is the player's.
fn by_ffmpeg(name: &str) -> Vec<f32> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/files")
        .join(name);
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-c:a",
            "libopus",
            "-i",
        ])
        .arg(&path)
        .args(["-f", "f32le", "-"])
        .output()
        .expect("ffmpeg runs");
    assert!(
        output.status.success(),
        "{}",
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

/// The furthest a sample of the file is from what ffmpeg gives in its
/// place, after checking that both give as many.
fn furthest_from_ffmpeg(name: &str) -> f32 {
    let reference = by_ffmpeg(name);
    let (_, audio) = decode(&file(name));
    assert_eq!(audio.len(), reference.len(), "the number of samples");
    audio
        .iter()
        .zip(&reference)
        .map(|(ours, theirs)| (ours - theirs).abs())
        .fold(0.0, f32::max)
}

/// A step of 16 bits and a half: the decoders are the same arithmetic,
/// rounded differently.
const SAME: f32 = 1.5 / 32768.0;

macro_rules! same_as_ffmpeg {
    ($($test:ident: $file:literal,)*) => {$(
        // nornheim: SOFT-120/AC3, SOFT-120/AC6, SOFT-123/AC3
        #[test]
        #[ignore = "needs the ffmpeg program"]
        fn $test() {
            let furthest = furthest_from_ffmpeg($file);

            assert!(furthest <= SAME, "{furthest}");
        }
    )*};
}

same_as_ffmpeg! {
    mono_file_is_decoded_to_what_ffmpeg_gives: "mono.opus",
    stereo_file_is_decoded_to_what_ffmpeg_gives: "stereo.opus",
    file_of_three_channels_is_decoded_to_what_ffmpeg_gives: "surround-3.opus",
    file_of_four_channels_is_decoded_to_what_ffmpeg_gives: "surround-4.opus",
    file_of_five_channels_is_decoded_to_what_ffmpeg_gives: "surround-5.opus",
    file_of_six_channels_is_decoded_to_what_ffmpeg_gives: "surround-6.opus",
    file_of_seven_channels_is_decoded_to_what_ffmpeg_gives: "surround-7.opus",
    file_of_eight_channels_is_decoded_to_what_ffmpeg_gives: "surround-8.opus",
    first_of_two_joined_files_is_decoded_to_what_ffmpeg_gives: "joined-first.opus",
    second_of_two_joined_files_is_decoded_to_what_ffmpeg_gives: "joined-second.opus",
}
