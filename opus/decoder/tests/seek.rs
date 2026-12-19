//! Seeking in an Opus file.

mod support;

use std::cell::Cell;
use std::io::{Cursor, Read, Seek, SeekFrom};

use softaux_opus::{Error, OpusFile};
use support::files::{decode, file, frames_in, open, pages, parts};

/// How far a sample after a seek may be from the same sample of the file
/// decoded from its start: a ten-thousandth of full scale. The decoder
/// begins a second before, with nothing of what came earlier; in these
/// files it then gives the same to the bit.
const NEAR_STRAIGHT: f32 = 1e-4;

/// A file of `name`'s packets `times` over, with `in_a_page` to a page.
fn repeated(name: &str, times: usize, in_a_page: usize) -> Vec<Vec<u8>> {
    let mut parts = parts(&file(name));
    parts.audio = std::iter::repeat_n(parts.audio.clone(), times)
        .flatten()
        .collect();
    let end = frames_in(&parts.audio);
    pages(&parts, in_a_page, end)
}

/// Half a minute of one channel, in pages of a tenth of a second.
fn half_a_minute() -> Vec<u8> {
    repeated("mono.opus", 40, 5).concat()
}

/// The frames from `frame` on that a seek there gives, `count` of them.
fn after_seek(bytes: &[u8], frame: u64, count: usize) -> Vec<f32> {
    let mut opus = open(bytes);
    let channels = opus.info().channels as usize;
    opus.seek(frame).expect("the seek is made");
    let mut audio = vec![0.0; count * channels];
    let mut filled = 0;
    while filled < audio.len() {
        let read = opus
            .read(&mut audio[filled..])
            .expect("the audio is decoded");
        if read == 0 {
            break;
        }
        filled += read;
    }
    audio.truncate(filled);
    audio
}

fn furthest_apart(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len(), "the number of samples");
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

// nornheim: SOFT-121/AC1
#[test]
fn seek_reports_the_frame_asked_for() {
    let bytes = half_a_minute();
    let mut opus = open(&bytes);

    assert_eq!(opus.seek(777_777).expect("the seek is made"), 777_777);
}

// nornheim: SOFT-121/AC1
#[test]
fn seek_beyond_the_end_reports_the_length() {
    let bytes = half_a_minute();
    let mut opus = open(&bytes);
    let frames = opus.info().frames;

    assert_eq!(opus.seek(frames + 5000).expect("the seek is made"), frames);
}

// nornheim: SOFT-121/AC1
#[test]
fn audio_read_after_a_seek_beyond_the_end_is_none() {
    let bytes = half_a_minute();
    let mut opus = open(&bytes);
    opus.seek(u64::MAX).expect("the seek is made");

    assert_eq!(opus.read(&mut [0.0; 960]).expect("the read is made"), 0);
}

// nornheim: SOFT-121/AC1, SOFT-121/AC2
#[test]
fn audio_after_a_seek_is_that_of_a_straight_decode_from_the_same_frame() {
    let bytes = half_a_minute();
    let (_, straight) = decode(&bytes);

    // Places inside a packet, at the start of one, at the start of a page,
    // and near the end.
    let mut furthest = 0.0f32;
    for frame in [
        4000usize,
        123_457,
        4800 * 100 - 312,
        960 * 700 - 312,
        1_390_000,
    ] {
        let audio = after_seek(&bytes, frame as u64, 9600);
        furthest = furthest.max(furthest_apart(&audio, &straight[frame..frame + 9600]));
    }
    assert!(furthest <= NEAR_STRAIGHT, "{furthest}");
}

// nornheim: SOFT-121/AC2
#[test]
fn stereo_audio_after_a_seek_is_that_of_a_straight_decode_from_the_same_frame() {
    let bytes = repeated("stereo.opus", 20, 5).concat();
    let (_, straight) = decode(&bytes);

    let audio = after_seek(&bytes, 301_234, 9600);

    let furthest = furthest_apart(&audio, &straight[301_234 * 2..(301_234 + 9600) * 2]);
    assert!(furthest <= NEAR_STRAIGHT, "{furthest}");
}

// nornheim: SOFT-121/AC2
#[test]
fn audio_after_a_seek_back_is_that_of_a_straight_decode_from_the_same_frame() {
    let bytes = half_a_minute();
    let (_, straight) = decode(&bytes);
    let mut opus = open(&bytes);
    opus.seek(1_000_000).expect("the seek is made");
    opus.read(&mut [0.0; 5000]).expect("the audio is decoded");

    opus.seek(200_000).expect("the seek is made");

    let mut audio = [0.0; 960];
    opus.read(&mut audio).expect("the audio is decoded");
    let furthest = furthest_apart(&audio, &straight[200_000..200_960]);
    assert!(furthest <= NEAR_STRAIGHT, "{furthest}");
}

// nornheim: SOFT-121/AC3
#[test]
fn audio_after_a_seek_to_within_a_second_of_the_start_is_decoded_from_the_start() {
    let bytes = half_a_minute();
    let (_, straight) = decode(&bytes);

    let audio = after_seek(&bytes, 40_000, 9600);

    // The same to the bit: nothing was left out before it.
    assert_eq!(audio, straight[40_000..49_600]);
}

// nornheim: SOFT-121/AC3
#[test]
fn audio_after_a_seek_to_the_start_is_what_the_file_begins_with() {
    let bytes = half_a_minute();
    let (_, straight) = decode(&bytes);
    let mut opus = open(&bytes);
    opus.read(&mut [0.0; 30_000]).expect("the audio is decoded");

    opus.seek(0).expect("the seek is made");

    let mut audio = [0.0; 9600];
    opus.read(&mut audio).expect("the audio is decoded");
    assert_eq!(audio, straight[..9600]);
}

// nornheim: SOFT-121/AC3
#[test]
fn seek_to_the_last_frame_gives_that_one_frame() {
    let bytes = half_a_minute();
    let (info, straight) = decode(&bytes);
    let last = info.frames - 1;

    let audio = after_seek(&bytes, last, 9600);

    assert_eq!(audio.len(), 1);
    let furthest = furthest_apart(&audio, &straight[last as usize..]);
    assert!(furthest <= NEAR_STRAIGHT, "{furthest}");
}

/// How many reads were made of a source, and of how many bytes.
#[derive(Default)]
struct Count {
    reads: Cell<usize>,
    bytes: Cell<u64>,
}

/// A source that counts the reads made of it.
struct Counted<'a, R> {
    inner: R,
    count: &'a Count,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.count.reads.set(self.count.reads.get() + 1);
        self.count.bytes.set(self.count.bytes.get() + read as u64);
        Ok(read)
    }
}

impl<R: Seek> Seek for Counted<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

// nornheim: SOFT-121/AC4
#[test]
fn seek_in_a_file_of_an_hour_makes_at_most_sixteen_reads() {
    // An hour of 64 kbit/s: 4,932 times the 0.74 seconds of `mono.opus`.
    let bytes = repeated("mono.opus", 4932, 50).concat();
    let count = Count::default();
    let source = Counted {
        inner: Cursor::new(bytes.as_slice()),
        count: &count,
    };
    let mut opus = OpusFile::open(source, false).expect("the file opens");
    let frames = opus.info().frames;
    let mut most = (0, 0);
    for tenth in 1..10 {
        let before = (count.reads.get(), count.bytes.get());
        opus.seek(frames / 10 * tenth + 12_345)
            .expect("the seek is made");
        let made = (count.reads.get() - before.0, count.bytes.get() - before.1);
        most = (most.0.max(made.0), most.1.max(made.1));
    }

    // Of 40 MB: eight or nine halvings and the reading through what is
    // left and the second before the frame, each read 64 KiB. Twelve were
    // made at most.
    assert!(most.0 <= 16 && most.1 <= 16 * 65_536, "{most:?}");
}

/// Half a minute with the page of audio at `index` damaged, and the frame
/// that page begins at.
fn with_a_damaged_page(index: usize) -> (Vec<u8>, usize) {
    let mut pages = repeated("mono.opus", 40, 5);
    let page = &mut pages[2 + index];
    let middle = page.len() / 2;
    page[middle] ^= 0x55;
    (pages.concat(), index * 4800 - 312)
}

// nornheim: SOFT-121/AC5
#[test]
fn audio_after_a_seek_past_a_damaged_page_is_that_of_the_whole_file_at_the_same_frame() {
    let (_, whole) = decode(&half_a_minute());
    let (damaged, page_begins) = with_a_damaged_page(100);
    let frame = page_begins + 60_000;

    let audio = after_seek(&damaged, frame as u64, 9600);

    let furthest = furthest_apart(&audio, &whole[frame..frame + 9600]);
    assert!(furthest <= NEAR_STRAIGHT, "{furthest}");
}

// nornheim: SOFT-121/AC5
#[test]
fn audio_after_a_seek_to_just_after_a_damaged_page_is_where_it_is_in_the_whole_file() {
    let (_, whole) = decode(&half_a_minute());
    let (damaged, page_begins) = with_a_damaged_page(100);
    // Half a second after the page: decoding begins before the page and
    // has only what follows it to go on.
    let frame = page_begins + 4800 + 24_000;

    let audio = after_seek(&damaged, frame as u64, 9600);

    let furthest = furthest_apart(&audio, &whole[frame..frame + 9600]);
    assert!(furthest <= NEAR_STRAIGHT, "{furthest}");
}

// nornheim: SOFT-121/AC5
#[test]
fn audio_after_a_seek_into_a_damaged_page_is_silence_to_the_end_of_the_page() {
    let (damaged, page_begins) = with_a_damaged_page(100);

    let audio = after_seek(&damaged, page_begins as u64 + 1000, 3800);

    assert_eq!(audio, [0.0; 3800]);
}

#[test]
fn seek_in_a_file_opened_for_its_tags_is_refused() {
    let bytes = half_a_minute();
    let mut opus = OpusFile::open(Cursor::new(bytes.as_slice()), true).expect("the file opens");

    let error = opus.seek(1000).expect_err("there is no audio");

    assert!(
        matches!(&error, Error::Invalid(reason) if reason == "the file was opened for its tags only"),
        "{error:?}"
    );
}
