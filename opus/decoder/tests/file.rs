//! Opus files: recognising them, their length, and their audio without
//! what the encoder added.

mod support;

use std::io::{Cursor, Read, Seek, SeekFrom};

use softaux_opus::{Error, Info, OpusFile, probe};
use support::files::{
    channel, decode, file, frames_in, furthest_from_tone, head_with, open, pages, parts,
    strongest_tone,
};

/// How far a decoded sample may be from the signal that was encoded. The
/// files' own are within 0.023 of it, and a tone of 1 kHz one frame out of
/// place is 0.065 from itself.
const NEAR: f32 = 0.04;

// nornheim: SOFT-120/AC1
#[test]
fn probe_of_an_opus_file_is_certain() {
    assert!(probe(&mut Cursor::new(file("mono.opus"))).expect("the file is read"));
}

// nornheim: SOFT-120/AC1
#[test]
fn probe_of_a_vorbis_file_in_ogg_is_no() {
    let answer = probe(&mut Cursor::new(file("vorbis.ogg"))).expect("the file is read");

    assert!(!answer);
}

// nornheim: SOFT-120/AC1
#[test]
fn probe_of_a_file_with_an_opus_header_after_other_bytes_is_no() {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend(file("mono.opus"));

    let answer = probe(&mut Cursor::new(bytes)).expect("the file is read");

    assert!(!answer);
}

// nornheim: SOFT-120/AC1
#[test]
fn vorbis_file_is_refused_as_not_opus() {
    let error = OpusFile::open(Cursor::new(file("vorbis.ogg")), false)
        .err()
        .expect("the file is refused");

    assert!(
        matches!(&error, Error::Unsupported(reason)
            if reason == "the file is not Opus: its first packet is not an Opus header"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC1
#[test]
fn file_that_is_not_ogg_is_refused_as_not_ogg() {
    let error = OpusFile::open(Cursor::new(b"RIFF....WAVE".to_vec()), false)
        .err()
        .expect("the file is refused");

    assert!(
        matches!(&error, Error::Unsupported(reason) if reason == "the file is not an Ogg file"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC2
#[test]
fn length_is_that_of_the_recording_to_the_frame() {
    let bytes = file("mono.opus");

    // 0.73 seconds, which is 36 and a half of the file's packets.
    assert_eq!(
        open(&bytes).info(),
        Info {
            channels: 1,
            frames: 35_040,
            bit_rate: (bytes.len() as u64 * 8 * 48_000 / 35_040) as u32,
        }
    );
}

/// A source that counts what is read from it.
struct Counted<R> {
    inner: R,
    read: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.read += read as u64;
        Ok(read)
    }
}

impl<R: Seek> Seek for Counted<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

/// A file of twelve minutes: the packets of `mono.opus` many times over.
fn long_file() -> (Vec<u8>, u64) {
    let mut parts = parts(&file("mono.opus"));
    parts.audio = std::iter::repeat_n(parts.audio.clone(), 1000)
        .flatten()
        .collect();
    let frames = frames_in(&parts.audio);
    (pages(&parts, 50, frames).concat(), frames - 312)
}

// nornheim: SOFT-120/AC2
#[test]
fn length_of_a_file_of_many_pages_is_what_its_last_page_states() {
    let (bytes, frames) = long_file();

    assert_eq!(open(&bytes).info().frames, frames);
}

// nornheim: SOFT-120/AC2, SOFT-122/AC5
#[test]
fn opening_a_long_file_reads_its_start_and_its_end_only() {
    let (bytes, _) = long_file();
    let mut source = Counted {
        inner: Cursor::new(bytes.as_slice()),
        read: 0,
    };

    OpusFile::open(&mut source, true).expect("the file opens");

    // Of 7.6 MB: the first pages, twice, and the last 128 KiB, each
    // rounded up to what is read at a time.
    assert!(bytes.len() > 7_000_000, "{}", bytes.len());
    assert!(source.read <= 400_000, "{} bytes were read", source.read);
}

// nornheim: SOFT-120/AC3
#[test]
fn audio_begins_with_the_first_frame_of_the_recording() {
    let (_, audio) = decode(&file("mono.opus"));

    // The 312 frames the encoder put first would move the tone by six and
    // a half of its periods.
    let furthest = furthest_from_tone(&audio[..4800], 1000.0, 0);
    assert!(furthest < NEAR, "{furthest}");
}

// nornheim: SOFT-120/AC3
#[test]
fn audio_ends_with_the_last_frame_of_the_recording() {
    let (_, audio) = decode(&file("mono.opus"));

    // The last packet goes on for 792 frames more than the recording.
    assert_eq!(audio.len(), 35_040);
}

// nornheim: SOFT-120/AC3, SOFT-122/AC5
#[test]
fn audio_of_a_file_opened_for_its_tags_is_refused() {
    let bytes = file("mono.opus");
    let mut opus = OpusFile::open(Cursor::new(bytes.as_slice()), true).expect("the file opens");

    let error = opus.read(&mut [0.0; 960]).expect_err("there is no audio");

    assert!(
        matches!(&error, Error::Invalid(reason) if reason == "the file was opened for its tags only"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC3
#[test]
fn file_cut_from_a_longer_stream_plays_from_its_own_first_page() {
    let original = parts(&file("mono.opus"));
    // What a recorder that joined a stream late would write: the pages
    // count from where the stream began, an hour before.
    const HOUR: u64 = 3600 * 48_000;
    let mut cut = pages(&original, 10, frames_in(&original.audio));
    let from_start = cut.clone();
    for (index, page) in cut.iter_mut().enumerate().skip(2) {
        *page = support::files::page_at(&original, 10, index - 2, HOUR);
    }

    assert_eq!(
        open(&cut.concat()).info().frames,
        open(&from_start.concat()).info().frames
    );
}

// nornheim: SOFT-120/AC4
#[test]
fn output_gain_of_the_header_is_applied_to_the_samples() {
    let original = parts(&file("mono.opus"));
    let mut quieter = original.clone();
    // Minus six decibels, in steps of 1/256.
    quieter.head = head_with(&original.head, 16, &(-6i16 * 256).to_le_bytes());
    let end = frames_in(&original.audio);
    let (_, plain) = decode(&pages(&original, 10, end).concat());

    let (_, audio) = decode(&pages(&quieter, 10, end).concat());

    let factor = 10f32.powf(-6.0 / 20.0);
    let expected: Vec<f32> = plain.iter().map(|sample| sample * factor).collect();
    assert_eq!(audio, expected);
}

// nornheim: SOFT-120/AC5
#[test]
fn two_files_cut_from_one_recording_are_together_as_long_as_it() {
    let first = open(&file("joined-first.opus")).info().frames;
    let second = open(&file("joined-second.opus")).info().frames;

    // A second, cut at frame 20,741.
    assert_eq!((first, second), (20_741, 27_259));
}

// nornheim: SOFT-120/AC5
#[test]
fn two_files_cut_from_one_recording_join_as_the_recording() {
    let (_, mut audio) = decode(&file("joined-first.opus"));
    audio.extend(decode(&file("joined-second.opus")).1);

    // A tone of 6 kHz one frame out of place is 0.38 from itself, so a
    // frame more or less at the join would show in all that follows it.
    let around_the_join = 20_741 - 480..20_741 + 4800;
    let furthest = furthest_from_tone(
        &audio[around_the_join.clone()],
        6000.0,
        around_the_join.start,
    );
    assert!(furthest < NEAR, "{furthest}");
}

/// The tone that is strongest in each channel of a file.
fn tones_of(name: &str) -> Vec<f64> {
    const TONES: [f64; 9] = [
        60.0, 400.0, 600.0, 800.0, 1000.0, 1200.0, 1400.0, 1600.0, 2000.0,
    ];
    let (info, audio) = decode(&file(name));
    let channels = info.channels as usize;
    (0..channels)
        .map(|index| strongest_tone(&channel(&audio, channels, index), &TONES))
        .collect()
}

// nornheim: SOFT-120/AC6
#[test]
fn stereo_channels_are_given_left_then_right() {
    assert_eq!(tones_of("stereo.opus"), [1000.0, 2000.0]);
}

// nornheim: SOFT-120/AC6
#[test]
fn three_channels_are_given_left_right_centre() {
    assert_eq!(tones_of("surround-3.opus"), [400.0, 600.0, 800.0]);
}

// nornheim: SOFT-120/AC6
#[test]
fn four_channels_are_given_front_pair_then_back_pair() {
    assert_eq!(tones_of("surround-4.opus"), [400.0, 600.0, 800.0, 1000.0]);
}

// nornheim: SOFT-120/AC6
#[test]
fn five_channels_are_given_front_pair_centre_then_back_pair() {
    assert_eq!(
        tones_of("surround-5.opus"),
        [400.0, 600.0, 800.0, 1000.0, 1200.0]
    );
}

// nornheim: SOFT-120/AC6
#[test]
fn six_channels_are_given_with_the_low_frequency_channel_fourth() {
    assert_eq!(
        tones_of("surround-6.opus"),
        [400.0, 600.0, 800.0, 60.0, 1000.0, 1200.0]
    );
}

// nornheim: SOFT-120/AC6
#[test]
fn seven_channels_are_given_with_back_centre_before_the_side_pair() {
    assert_eq!(
        tones_of("surround-7.opus"),
        [400.0, 600.0, 800.0, 60.0, 1000.0, 1200.0, 1400.0]
    );
}

// nornheim: SOFT-120/AC6
#[test]
fn eight_channels_are_given_with_the_back_pair_before_the_side_pair() {
    assert_eq!(
        tones_of("surround-8.opus"),
        [400.0, 600.0, 800.0, 60.0, 1000.0, 1200.0, 1400.0, 1600.0]
    );
}

/// What opening `mono.opus` with another header packet is refused with.
fn refusal(head: impl FnOnce(&[u8]) -> Vec<u8>) -> Error {
    let mut parts = parts(&file("mono.opus"));
    parts.head = head(&parts.head);
    let bytes = pages(&parts, 10, frames_in(&parts.audio)).concat();
    OpusFile::open(Cursor::new(bytes), false)
        .err()
        .expect("the file is refused")
}

// nornheim: SOFT-120/AC7
#[test]
fn header_of_an_unknown_version_is_refused_naming_the_version() {
    let error = refusal(|head| head_with(head, 8, &[0x10]));

    assert!(
        matches!(&error, Error::Unsupported(reason)
            if reason == "the Opus header is of version 16, which is not known"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC7
#[test]
fn header_with_no_channels_is_refused_saying_so() {
    let error = refusal(|head| head_with(head, 9, &[0]));

    assert!(
        matches!(&error, Error::Invalid(reason)
            if reason == "the Opus header says the file has no channels"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC7
#[test]
fn header_that_is_cut_off_is_refused_with_its_length() {
    let error = refusal(|head| head[..12].to_vec());

    assert!(
        matches!(&error, Error::Invalid(reason)
            if reason == "the Opus header is cut off: 12 bytes of at least 19"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC7
#[test]
fn header_with_three_channels_and_no_table_is_refused_naming_the_count() {
    let error = refusal(|head| head_with(head, 9, &[3]));

    assert!(
        matches!(&error, Error::Invalid(reason)
            if reason == "the Opus header says 3 channels in the layout for one or two"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC7
#[test]
fn header_with_nine_channels_of_speakers_is_refused_naming_the_count() {
    let error = refusal(|head| {
        let mut head = head_with(head, 9, &[9]);
        head[18] = 1;
        head.extend([5, 4, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        head
    });

    assert!(
        matches!(&error, Error::Invalid(reason)
            if reason == "the Opus header says 9 channels in the layout for at most 8"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC7
#[test]
fn header_of_channels_without_speaker_positions_is_refused_naming_the_family() {
    let error = refusal(|head| {
        let mut head = head_with(head, 18, &[255]);
        head.extend([1, 0, 0]);
        head
    });

    assert!(
        matches!(&error, Error::Unsupported(reason)
            if reason == "the Opus file's channels have no speaker positions (channel mapping family 255)"),
        "{error:?}"
    );
}

/// A header for two channels with a table: this many streams, this many
/// of them stereo, and the two channels' places.
fn with_table(head: &[u8], table: [u8; 4]) -> Vec<u8> {
    let mut head = head_with(head, 9, &[2]);
    head[18] = 1;
    head.extend(table);
    head
}

// nornheim: SOFT-120/AC7
#[test]
fn header_whose_table_is_cut_off_is_refused_saying_so() {
    let error = refusal(|head| {
        let mut head = with_table(head, [1, 1, 0, 1]);
        head.truncate(head.len() - 1);
        head
    });

    assert!(
        matches!(&error, Error::Invalid(reason)
            if reason == "the Opus header's table of channels is cut off"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC7
#[test]
fn header_with_no_streams_is_refused_saying_so() {
    let error = refusal(|head| with_table(head, [0, 0, 255, 255]));

    assert!(
        matches!(&error, Error::Invalid(reason)
            if reason == "the Opus header says the packets hold no streams"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC7
#[test]
fn header_with_more_stereo_streams_than_streams_is_refused_naming_both() {
    let error = refusal(|head| with_table(head, [1, 2, 0, 1]));

    assert!(
        matches!(&error, Error::Invalid(reason)
            if reason == "the Opus header says 2 of its 1 streams are stereo"),
        "{error:?}"
    );
}

// nornheim: SOFT-120/AC7
#[test]
fn header_naming_a_channel_its_streams_do_not_hold_is_refused_naming_it() {
    let error = refusal(|head| with_table(head, [1, 0, 0, 1]));

    assert!(
        matches!(&error, Error::Invalid(reason)
            if reason == "the Opus header names channel 1 of the 1 its streams hold"),
        "{error:?}"
    );
}

/// `mono.opus` with five packets to a page, which makes eight pages of
/// audio, and its audio.
fn eight_pages() -> (Vec<Vec<u8>>, Vec<f32>) {
    let parts = parts(&file("mono.opus"));
    let pages = pages(&parts, 5, 35_040 + 312);
    let (_, audio) = decode(&pages.concat());
    (pages, audio)
}

/// The frames of the recording that the fourth page of audio holds: its
/// five packets of 960, less the 312 the encoder put first.
const FOURTH_PAGE: std::ops::Range<usize> = 3 * 4800 - 312..4 * 4800 - 312;

#[test]
fn audio_of_a_lost_page_is_given_as_silence_of_its_length() {
    let (mut pages, _) = eight_pages();
    pages.remove(2 + 3);

    let (_, audio) = decode(&pages.concat());

    assert_eq!(audio[FOURTH_PAGE], [0.0; 4800]);
}

#[test]
fn audio_after_a_lost_page_is_where_it_was_in_the_recording() {
    let (mut pages, _) = eight_pages();
    pages.remove(2 + 3);

    let (_, audio) = decode(&pages.concat());

    // From a tenth of a second on, by when the decoder has found its
    // footing again.
    let after = FOURTH_PAGE.end + 4800;
    let furthest = furthest_from_tone(&audio[after..], 1000.0, after);
    assert!(furthest < NEAR, "{furthest}");
}

#[test]
fn file_with_a_lost_page_is_as_long_as_the_whole_one() {
    let (mut pages, whole) = eight_pages();
    pages.remove(2 + 3);

    let (_, audio) = decode(&pages.concat());

    assert_eq!(audio.len(), whole.len());
}

#[test]
fn audio_after_a_packet_that_is_no_opus_is_where_it_was_in_the_recording() {
    let mut parts = parts(&file("mono.opus"));
    // A packet that says it holds a number of frames and ends before the
    // number.
    parts.audio[12] = vec![0xff];
    let pages = pages(&parts, 5, 35_040 + 312);

    let (_, audio) = decode(&pages.concat());

    // The page after the one the packet is in, and a tenth of a second.
    let after = 3 * 4800 - 312 + 4800;
    let furthest = furthest_from_tone(&audio[after..], 1000.0, after);
    assert!(furthest < NEAR, "{furthest}");
}

#[test]
fn file_cut_off_in_its_audio_is_as_long_as_its_whole_pages() {
    let (pages, _) = eight_pages();
    let mut bytes = pages[..2 + 4].concat();
    bytes.extend_from_slice(&pages[2 + 4][..100]);

    let (info, audio) = decode(&bytes);

    // Four pages of five packets, less what the encoder put first.
    assert_eq!((info.frames, audio.len()), (4 * 4800 - 312, 4 * 4800 - 312));
}
