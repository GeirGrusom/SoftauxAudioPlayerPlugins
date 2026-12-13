//! MP3 files for the Softaux MP3 decoder plugin.
//!
//! The decoding of an MP3 frame is the `nanomp3` crate's, a port of minimp3
//! to safe Rust. This crate is what the player needs around it: whether a
//! file is MP3 at all ([`probe`]), its ID3 tags and pictures ([`id3`]), its
//! format and length without decoding it ([`Mp3::open`]), and playing it
//! from any sample without what the encoder added ([`Mp3::read`] and
//! [`Mp3::seek`]).
//!
//! Two words are kept apart here. An MP3 frame is the format's unit, a
//! header and the data for 1152 or 576 samples. A sample is one value for
//! each channel at one moment.
//!
//! The crate uses no `unsafe`, and neither does `nanomp3`. It is kept apart
//! from the plugin so that it builds and is tested natively.

mod audio;

/// The ID3 reader, which is a crate of its own.
pub use softaux_id3 as id3;

use std::io::{self, Read, Seek, SeekFrom};

use nanomp3::VbrTag;

use audio::{Audio, Layout};

pub use audio::LONGEST_WALK;

pub use id3::{Picture, Tag};

/// How much of the audio's start is looked at when a file is opened. A file
/// in which no MP3 frame begins within it is not opened.
const HEAD: usize = 64 * 1024;
/// How much of the audio's start `probe` looks at.
const PROBED: usize = 16 * 1024;
/// How much of the file's end is looked at for the tags there.
const TAIL: usize = 64 * 1024;
/// An ID3v2 tag larger than this is passed over without being read.
const LARGEST_TAG: u64 = 32 * 1024 * 1024;
/// How many MP3 frames must share a bit rate for a file without an
/// information frame to be taken as having a constant one.
const CHECKED_FRAMES: usize = 16;
/// How many MP3 frames must follow one another for `probe` to be certain.
const FRAMES_IN_A_ROW: usize = 3;

/// Why a file could not be opened or decoded.
#[derive(Debug)]
pub enum Error {
    /// Reading from the source failed.
    Io(io::Error),
    /// The file is MPEG audio of a kind this crate does not play. The text
    /// names which.
    Unsupported(String),
    /// The file breaks the format's rules or holds no MP3 audio. The text
    /// names what was wrong.
    Invalid(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(error) => write!(formatter, "reading failed: {error}"),
            Error::Unsupported(reason) | Error::Invalid(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}

/// How sure [`probe`] is that a file is MP3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// MP3 frames follow one another from where the audio should begin.
    Certain,
    /// There are MP3 frames, but other bytes come first, or the file ends
    /// before there are enough of them to be sure.
    Possible,
    No,
}

/// What is known of a file's audio without decoding it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub sample_rate: u32,
    pub channels: u32,
    /// The length in samples. Exact when the file states it. Otherwise
    /// worked out from the size and the bit rate: right to an MP3 frame
    /// when the bit rate is constant, and near the truth when it is not.
    /// None when the audio has no frame to take a bit rate from.
    pub samples: Option<u64>,
    /// Bits a second: over the whole file when it states its length, and
    /// otherwise the bit rate, or the average of the bit rates, of the
    /// frames looked at.
    pub bit_rate: u32,
}

/// Reads up to `length` bytes from `position`: fewer only at the end of the
/// source.
fn read_at<R: Read + Seek>(source: &mut R, position: u64, length: usize) -> io::Result<Vec<u8>> {
    source.seek(SeekFrom::Start(position))?;
    let mut bytes = Vec::new();
    source.take(length as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Whether the source holds an MP3 file. Reads the header of an ID3v2 tag
/// at the start, and at most 16 KiB from where the audio should begin.
pub fn probe<R: Read + Seek>(source: &mut R) -> io::Result<Probe> {
    let size = source.seek(SeekFrom::End(0))?;
    let start = read_at(source, 0, id3::V2_HEADER)?;
    let audio = id3::v2_len(&start).unwrap_or(0);
    if audio >= size {
        return Ok(Probe::No);
    }
    let window = read_at(source, audio, PROBED)?;
    let whole = audio + window.len() as u64 == size;
    Ok(recognise(&window, whole))
}

/// What the start of the audio says. `whole` is true when `window` runs to
/// the end of the file.
fn recognise(window: &[u8], whole: bool) -> Probe {
    let mut frames = nanomp3::frames(window);
    let Some(first) = frames.next() else {
        return Probe::No;
    };
    if first.layer != 3 {
        return Probe::No;
    }
    let mut in_a_row = 1;
    let mut next = first.offset + first.data.len();
    for frame in frames.take(FRAMES_IN_A_ROW - 1) {
        if frame.offset != next || frame.layer != 3 || frame.sample_rate != first.sample_rate {
            break;
        }
        in_a_row += 1;
        next = frame.offset + frame.data.len();
    }
    match (in_a_row == FRAMES_IN_A_ROW, first.offset == 0) {
        (true, true) => Probe::Certain,
        (true, false) => Probe::Possible,
        (false, _) if whole => Probe::Possible,
        (false, _) => Probe::No,
    }
}

/// `number * multiplier / divisor`, without the product running over.
fn scaled(number: u64, multiplier: u64, divisor: u64) -> u64 {
    let scaled = u128::from(number) * u128::from(multiplier) / u128::from(divisor.max(1));
    u64::try_from(scaled).unwrap_or(u64::MAX)
}

/// What the start of a file's audio says of it.
struct Examined {
    info: Info,
    /// Where in the audio the first MP3 frame that is played begins.
    first: u64,
    frame_samples: u64,
    /// How many samples at the start are not the audio that was encoded.
    added_at_start: u64,
    /// How many MP3 frames the file states it has. With it, the length in
    /// `info` is one the file states; without it, one worked out from the
    /// size on the strength of the first frames alone, or none.
    frames: Option<u64>,
    /// When the file states no length: the bit rates of its first frames,
    /// in kbit/s.
    rates: Vec<u32>,
}

/// How many samples audio of `bytes` bytes holds at a bit rate, to the
/// nearest whole MP3 frame: a frame's size is not a whole number of bytes
/// at most bit rates, and the encoder evens it out with a byte more in
/// some frames.
fn length_from_size(bytes: u64, bit_rate: u32, sample_rate: u32, frame_samples: u64) -> u64 {
    let frame_bits = u64::from(bit_rate) * frame_samples;
    let count = scaled(
        bytes * 8 * u64::from(sample_rate) + frame_bits / 2,
        1,
        frame_bits,
    );
    count * frame_samples
}

/// The format and length of the audio that `head` is the start of, when the
/// audio is `audio_bytes` long in all.
fn examine(head: &[u8], audio_bytes: u64) -> Result<Examined, Error> {
    let mut frames = nanomp3::frames(head);
    let first = frames.next().ok_or_else(|| {
        Error::Invalid(format!(
            "no MP3 frame was found in the first {} bytes of the audio",
            head.len()
        ))
    })?;
    if first.layer != 3 {
        return Err(Error::Unsupported(format!(
            "MPEG audio Layer {} is not played, only Layer III",
            if first.layer == 1 { "I" } else { "II" }
        )));
    }
    if first.bitrate_kbps == 0 {
        return Err(Error::Unsupported(
            "a free-format MP3 stream, one with a bit rate of its own, is not played".to_owned(),
        ));
    }
    let sample_rate = first.sample_rate;
    let channels = u32::from(first.channels.num());
    let frame_samples = first.samples as u64;
    let frame_end = (first.offset + first.data.len()) as u64;

    // The information frame is the first MP3 frame of most files. It holds
    // no audio; it states how many frames follow, and what the encoder
    // added at the start and the end.
    let information = VbrTag::parse(first.data);
    if let Some(VbrTag {
        frames: Some(count),
        encoder_delay_padding,
    }) = information
    {
        // The decoder delays the audio by 529 samples of its own, which
        // come out of the padding at the end.
        let (delay, padding) = match encoder_delay_padding {
            Some((delay, padding)) => (
                u64::from(delay) + 529,
                u64::from(padding).saturating_sub(529),
            ),
            None => (0, 0),
        };
        let mut samples = frame_samples * u64::from(count);
        if samples >= delay {
            samples -= delay;
        }
        if samples >= padding {
            samples -= padding;
        }
        let bytes = audio_bytes.saturating_sub(frame_end);
        let bit_rate = match samples {
            0 => first.bitrate_kbps * 1000,
            samples => u32::try_from(scaled(bytes * 8, u64::from(sample_rate), samples))
                .unwrap_or(u32::MAX),
        };
        let info = Info {
            sample_rate,
            channels,
            samples: Some(samples),
            bit_rate,
        };
        return Ok(Examined {
            info,
            first: frame_end,
            frame_samples,
            added_at_start: delay,
            frames: Some(u64::from(count)),
            rates: Vec::new(),
        });
    }

    // Without a stated length: when the first frames share a bit rate it is
    // taken to be constant, and the length follows from the size.
    let (audio_from, rates) = if information.is_some() {
        (frame_end, Vec::new())
    } else {
        (first.offset as u64, vec![first.bitrate_kbps])
    };
    let rates: Vec<u32> = rates
        .into_iter()
        .chain(frames.map(|frame| frame.bitrate_kbps))
        .take(CHECKED_FRAMES)
        .collect();
    let bit_rate = rates.first().copied().unwrap_or(first.bitrate_kbps) * 1000;
    let constant = !rates.is_empty() && rates.iter().all(|&rate| rate * 1000 == bit_rate);
    let samples = constant.then(|| {
        let bytes = audio_bytes.saturating_sub(audio_from);
        length_from_size(bytes, bit_rate, sample_rate, frame_samples)
    });
    let info = Info {
        sample_rate,
        channels,
        samples,
        bit_rate,
    };
    Ok(Examined {
        info,
        first: audio_from,
        frame_samples,
        added_at_start: 0,
        frames: None,
        rates,
    })
}

/// An open MP3 file.
pub struct Mp3<R> {
    info: Info,
    tags: Vec<Tag>,
    pictures: Vec<Picture>,
    /// None when the file was opened for its tags only.
    audio: Option<Audio<R>>,
}

impl<R: Read + Seek> Mp3<R> {
    /// Opens a file: reads the tags at both its ends and the start of its
    /// audio. With `tags_only` nothing more is read, then or later.
    pub fn open(mut source: R, tags_only: bool) -> Result<Self, Error> {
        let size = source.seek(SeekFrom::End(0))?;
        let mut tags = Vec::new();
        let mut pictures = Vec::new();

        let start = read_at(&mut source, 0, id3::V2_HEADER)?;
        let audio = id3::v2_len(&start).unwrap_or(0);
        if audio > size {
            return Err(Error::Invalid(format!(
                "the ID3v2 tag says it is {audio} bytes long, in a file of {size} bytes"
            )));
        }
        if (1..=LARGEST_TAG).contains(&audio) {
            let tag = read_at(&mut source, 0, audio as usize)?;
            let read = id3::read_v2(&tag);
            tags = read.tags;
            pictures = read.pictures;
        }

        // The tags at the end: ID3v1, and APEv2, which is only passed over.
        let tail_length = usize::try_from(size - audio).map_or(TAIL, |rest| rest.min(TAIL));
        let tail = read_at(&mut source, size - tail_length as u64, tail_length)?;
        let trailing = (tail.len() - nanomp3::strip_trailing_tags(&tail).len()) as u64;
        if tags.is_empty()
            && let Some(block) = tail.len().checked_sub(id3::V1_SIZE)
            && let Some(read) = id3::read_v1(&tail[block..])
        {
            tags = read;
        }

        let audio_bytes = size - audio - trailing;
        let head_length = usize::try_from(audio_bytes).map_or(HEAD, |rest| rest.min(HEAD));
        let head = read_at(&mut source, audio, head_length)?;
        let examined = examine(&head, audio_bytes)?;
        let mut info = examined.info;
        let stated = examined.frames.is_some();
        // A length worked out from the size is right only if the bit rate
        // stays what it was at the start, so the middle and the end of the
        // audio are looked at too. Where it does not stay, the length is
        // worked out from the average of the bit rates seen in the three
        // places, which is near the truth and not on it.
        if !stated && !examined.rates.is_empty() {
            let mut rates = examined.rates.clone();
            let last = audio + audio_bytes.saturating_sub(PROBED as u64);
            for position in [audio + audio_bytes / 2, last] {
                let window_length = usize::try_from(audio + audio_bytes - position)
                    .map_or(PROBED, |rest| rest.min(PROBED));
                let window = read_at(&mut source, position, window_length)?;
                rates.extend(nanomp3::frames(&window).map(|frame| frame.bitrate_kbps));
            }
            if rates.iter().any(|&rate| rate != rates[0]) {
                // Every frame lasts as long as another, so the mean of the
                // frames' bit rates is the bit rate of them together.
                let sum: u64 = rates.iter().map(|&rate| u64::from(rate) * 1000).sum();
                let average = (sum / rates.len() as u64) as u32;
                info.bit_rate = average;
                info.samples = Some(length_from_size(
                    audio_bytes.saturating_sub(examined.first),
                    average,
                    info.sample_rate,
                    examined.frame_samples,
                ));
            }
        }

        let audio = (!tags_only).then(|| {
            let layout = Layout {
                first: audio + examined.first,
                end: audio + audio_bytes,
                sample_rate: info.sample_rate,
                channels: info.channels as usize,
                frame_samples: examined.frame_samples,
                added_at_start: examined.added_at_start,
                // Only a length the file states ends the audio: one worked
                // out from the size may be short of it.
                stated: info.samples.filter(|_| stated),
                frames: examined.frames,
                bit_rate: info.bit_rate,
            };
            Audio::new(source, layout)
        });
        Ok(Self {
            info,
            tags,
            pictures,
            audio,
        })
    }

    pub fn info(&self) -> Info {
        self.info
    }

    /// The tags, in the order the file has them.
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn pictures(&self) -> &[Picture] {
        &self.pictures
    }

    /// Decodes into `out`, one value for each channel in turn, and returns
    /// how many values were written: a whole number of samples. Nothing at
    /// the end of the audio.
    ///
    /// An MP3 frame that cannot be decoded is given as silence, so that
    /// what follows it stays where it was. Bytes that are no MP3 frame are
    /// passed over.
    pub fn read(&mut self, out: &mut [f32]) -> Result<usize, Error> {
        let audio = self.audio.as_mut().ok_or_else(tags_only)?;
        // Only whole samples are asked for.
        let whole = out.len() - out.len() % self.info.channels as usize;
        Ok(audio.read(&mut out[..whole])?)
    }

    /// Moves to a sample, counted from the first one played, and returns
    /// the sample reached: the one asked for, or the length when the file
    /// states it, or the frames have been counted to the end, and the
    /// sample is beyond it. A length worked out from the size does not
    /// hold a seek back: the audio may go on beyond it.
    ///
    /// A seek to where the file has been played, or to less than
    /// [`LONGEST_WALK`] bytes beyond it, is exact: the frames between are
    /// counted from their headers. Further than that the place is worked
    /// out from the size of the file, and what plays is near the sample
    /// asked for; see [`Mp3::position_is_worked_out`].
    pub fn seek(&mut self, sample: u64) -> Result<u64, Error> {
        let audio = self.audio.as_mut().ok_or_else(tags_only)?;
        Ok(audio.seek(sample)?)
    }

    /// Sets how many bytes of the file a seek may go through to count
    /// frames before it works its place out from the size instead. For a
    /// source that is dear to read from, and for tests.
    pub fn set_longest_walk(&mut self, bytes: u64) {
        if let Some(audio) = &mut self.audio {
            audio.set_longest_walk(bytes);
        }
    }

    /// Whether the last seek worked its place out from the size of the
    /// file: the position is then near the truth and not on it.
    pub fn position_is_worked_out(&self) -> bool {
        self.audio
            .as_ref()
            .is_some_and(Audio::position_is_worked_out)
    }
}

fn tags_only() -> Error {
    Error::Unsupported("the file was opened for its tags only".to_owned())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// An MP3 frame that holds silence: a header, and zeroes for the rest.
    /// `second` and `third` are the header's bytes after the sync byte:
    /// version and layer, then bit rate and sample rate.
    fn frame(second: u8, third: u8, size: usize) -> Vec<u8> {
        let mut frame = vec![0xff, second, third, 0x00];
        frame.resize(size, 0);
        frame
    }

    /// MPEG-1 Layer III, 44.1 kHz stereo at 128 kbit/s: 417 bytes.
    fn frame_128() -> Vec<u8> {
        frame(0xfb, 0x90, 417)
    }

    /// The same at 160 kbit/s: 522 bytes.
    fn frame_160() -> Vec<u8> {
        frame(0xfb, 0xa0, 522)
    }

    fn frames(count: usize) -> Vec<u8> {
        frame_128().repeat(count)
    }

    /// An information frame that states `count` frames, and with `lame`
    /// the delay and padding an encoder added.
    fn information(count: u32, lame: Option<(u16, u16)>) -> Vec<u8> {
        let mut frame = frame_128();
        // After the header and 32 bytes of side information.
        let mut at = 36;
        let mut put = |bytes: &[u8]| {
            frame[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        };
        put(b"Xing");
        put(&[0, 0, 0, 1]);
        put(&count.to_be_bytes());
        if let Some((delay, padding)) = lame {
            put(b"LAME3.100");
            put(&[0; 12]);
            put(&[
                (delay >> 4) as u8,
                ((delay & 0xf) << 4) as u8 | (padding >> 8) as u8,
                padding as u8,
            ]);
        }
        frame
    }

    fn id3v2(body: usize) -> Vec<u8> {
        let mut tag = vec![
            b'I',
            b'D',
            b'3',
            4,
            0,
            0,
            0,
            0,
            (body >> 7) as u8,
            (body & 0x7f) as u8,
        ];
        tag.resize(10 + body, 0);
        tag
    }

    fn probed(file: Vec<u8>) -> Probe {
        probe(&mut Cursor::new(file)).unwrap()
    }

    fn info(file: Vec<u8>) -> Info {
        Mp3::open(Cursor::new(file), true).unwrap().info()
    }

    fn refusal(file: Vec<u8>) -> String {
        match Mp3::open(Cursor::new(file), true) {
            Err(Error::Unsupported(reason)) => format!("unsupported: {reason}"),
            Err(Error::Invalid(reason)) => format!("invalid: {reason}"),
            Err(Error::Io(error)) => format!("io: {error}"),
            Ok(_) => "opened".to_owned(),
        }
    }

    #[test]
    fn file_of_mp3_frames_from_its_start_probes_as_certain() {
        assert_eq!(probed(frames(20)), Probe::Certain);
    }

    #[test]
    fn file_of_mp3_frames_after_an_id3v2_tag_probes_as_certain() {
        let mut file = id3v2(300);
        file.extend(frames(20));
        assert_eq!(probed(file), Probe::Certain);
    }

    #[test]
    fn file_with_other_bytes_before_its_mp3_frames_probes_as_possible() {
        let mut file = vec![0x55; 700];
        file.extend(frames(20));
        assert_eq!(probed(file), Probe::Possible);
    }

    #[test]
    fn file_that_ends_after_two_mp3_frames_probes_as_possible() {
        assert_eq!(probed(frames(2)), Probe::Possible);
    }

    #[test]
    fn file_without_mp3_frames_probes_as_no() {
        assert_eq!(probed(vec![0x55; 40_000]), Probe::No);
    }

    #[test]
    fn flac_file_that_begins_with_an_id3v2_tag_probes_as_no() {
        let mut file = id3v2(300);
        file.extend_from_slice(b"fLaC\x80\x00\x00\x22");
        file.extend_from_slice(&[0x12; 30_000]);
        assert_eq!(probed(file), Probe::No);
    }

    #[test]
    fn file_of_layer_ii_frames_probes_as_no() {
        // MPEG-1 Layer II at 128 kbit/s and 44.1 kHz: 417 bytes.
        assert_eq!(probed(frame(0xfd, 0x80, 417).repeat(20)), Probe::No);
    }

    #[test]
    fn format_is_read_from_the_first_mp3_frame() {
        let info = info(frames(20));
        assert_eq!((info.sample_rate, info.channels), (44_100, 2));
    }

    #[test]
    fn mono_file_of_mpeg_2_has_one_channel_at_its_sample_rate() {
        // MPEG-2 Layer III, 22.05 kHz mono at 64 kbit/s: 208 bytes.
        let file = [0xff, 0xf3, 0x80, 0xc0]
            .into_iter()
            .chain(std::iter::repeat_n(0, 204))
            .collect::<Vec<u8>>()
            .repeat(20);
        let info = info(file);
        assert_eq!((info.sample_rate, info.channels), (22_050, 1));
    }

    #[test]
    fn file_with_an_information_frame_is_as_long_as_the_frames_it_states() {
        let mut file = information(50, None);
        file.extend(frames(50));
        assert_eq!(info(file).samples, Some(50 * 1152));
    }

    #[test]
    fn length_leaves_out_what_the_encoder_and_the_decoder_added() {
        let mut file = information(50, Some((576, 1000)));
        file.extend(frames(50));
        // The delay and the decoder's 529 samples at the start; at the end
        // the padding less those 529, which come out of it.
        assert_eq!(
            info(file).samples,
            Some(50 * 1152 - (576 + 529) - (1000 - 529))
        );
    }

    #[test]
    fn file_of_one_bit_rate_without_an_information_frame_has_its_length_from_its_size() {
        assert_eq!(info(frames(100)).samples, Some(100 * 1152));
    }

    #[test]
    fn length_from_the_size_leaves_out_the_tags_at_both_ends() {
        let mut file = id3v2(300);
        file.extend(frames(100));
        file.extend_from_slice(b"TAG");
        file.extend_from_slice(&[0; 125]);
        assert_eq!(info(file).samples, Some(100 * 1152));
    }

    #[test]
    fn file_of_two_bit_rates_in_equal_parts_has_a_length_within_a_tenth_of_the_truth() {
        let mut file = frames(400);
        file.extend(frame_160().repeat(400));
        let length = info(file).samples.unwrap();
        assert!(length.abs_diff(800 * 1152) < 80 * 1152, "{length} samples");
    }

    #[test]
    fn file_whose_bit_rate_changes_after_its_start_has_a_bit_rate_between_its_two() {
        let mut file = frames(400);
        file.extend(frame_160().repeat(400));
        let bit_rate = info(file).bit_rate;
        assert!(
            (128_001..160_000).contains(&bit_rate),
            "{bit_rate} bits a second"
        );
    }

    #[test]
    fn file_whose_bit_rate_changes_in_its_middle_only_is_told_shorter_than_at_its_first_bit_rate() {
        let mut file = frames(400);
        file.extend(frame_160().repeat(40));
        file.extend(frames(400));
        // The frames in the middle are larger, so the same bytes hold less
        // audio than at the bit rate of the start: 840 frames, where the
        // first bit rate alone would say 850.
        let length = info(file).samples.unwrap();
        assert!(
            (800 * 1152..850 * 1152).contains(&length),
            "{length} samples"
        );
    }

    #[test]
    fn audio_of_an_information_frame_without_a_count_and_nothing_after_has_no_known_length() {
        let mut file = information(0, None);
        // The flag that says a count follows is taken away.
        file[43] = 0;
        assert_eq!(info(file).samples, None);
    }

    #[test]
    fn bit_rate_is_the_size_of_the_audio_over_its_length() {
        let mut file = information(100, None);
        file.extend(frames(100));
        // 417 bytes for 1152 samples at 44.1 kHz.
        assert_eq!(info(file).bit_rate, 417 * 8 * 44_100 / 1152);
    }

    #[test]
    fn layer_ii_file_is_refused_naming_the_layer() {
        assert_eq!(
            refusal(frame(0xfd, 0x80, 417).repeat(20)),
            "unsupported: MPEG audio Layer II is not played, only Layer III"
        );
    }

    #[test]
    fn file_without_an_mp3_frame_is_refused_saying_how_far_was_looked() {
        assert_eq!(
            refusal(vec![0x55; 100_000]),
            "invalid: no MP3 frame was found in the first 65536 bytes of the audio"
        );
    }

    #[test]
    fn id3v2_tag_longer_than_the_file_is_refused_naming_both_sizes() {
        let mut file = id3v2(300);
        file.truncate(200);
        assert_eq!(
            refusal(file),
            "invalid: the ID3v2 tag says it is 310 bytes long, in a file of 200 bytes"
        );
    }

    #[test]
    fn tags_of_an_id3v1_tag_are_given_when_there_is_no_id3v2_tag() {
        let mut file = frames(20);
        let mut block = b"TAGSo What".to_vec();
        block.resize(127, 0);
        block.push(8);
        file.extend(block);
        let opened = Mp3::open(Cursor::new(file), true).unwrap();
        assert_eq!(
            opened.tags(),
            [
                Tag {
                    key: "title".to_owned(),
                    value: "So What".to_owned()
                },
                Tag {
                    key: "genre".to_owned(),
                    value: "Jazz".to_owned()
                },
            ]
        );
    }

    #[test]
    fn decoding_a_file_opened_for_its_tags_only_fails_saying_so() {
        let mut opened = Mp3::open(Cursor::new(frames(20)), true).unwrap();
        let error = opened.read(&mut [0.0; 64]).unwrap_err();
        assert_eq!(error.to_string(), "the file was opened for its tags only");
    }
}
