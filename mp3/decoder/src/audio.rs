//! Playing the audio of an MP3 file: decoding its frames in turn with the
//! `nanomp3` frame decoder, cutting what the encoder added, and seeking.
//!
//! An MP3 frame does not say which sample it holds, so a seek has to know
//! how many frames come before its target. The frames passed while playing
//! are noted, and a seek beyond them goes through the headers of the frames
//! between, which is exact. When that would mean reading more than a set
//! amount of the file, the place is worked out from the size instead, and
//! playing goes on from there at once: the position is then near the truth
//! and not on it, until a seek back to where the frames were counted.

use std::io::{self, Read, Seek, SeekFrom};

use nanomp3::{DecodeError, Decoder, MAX_SAMPLES_PER_FRAME};

/// How much the frame decoder is given to look ahead in: it takes a header
/// for a frame's only when the frames after it are where they should be.
const AHEAD: usize = 16 * 1024;
/// How much is read from the source at a time.
const PIECE: usize = 64 * 1024;
/// How much of the file a seek goes through to count frames, unless told
/// otherwise. Beyond it the place is worked out from the size.
pub const LONGEST_WALK: u64 = 8 * 1024 * 1024;
/// How many frames are decoded before a seek's target and dropped, after
/// the frames that fill the bit reservoir: what a frame's output takes
/// from the frames before it.
const SETTLING_FRAMES: u64 = 4;
/// The most a frame's data can begin before the frame itself, in bytes.
const RESERVOIR: u64 = 511;
/// The most of a frame that is not such data: header, checksum and side
/// information.
const FRAME_OVERHEAD: u64 = 38;
/// How many frames before its target a seek to a worked-out place starts
/// decoding.
const RUN_UP_FRAMES: u64 = 8;

/// Where the audio is in the file, and what is known of it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Layout {
    /// Where the first MP3 frame that holds audio begins, or bytes before
    /// it that are no frame.
    pub first: u64,
    /// Where the audio ends: the start of the tags at the end of the file.
    pub end: u64,
    pub sample_rate: u32,
    pub channels: usize,
    /// How many samples an MP3 frame holds.
    pub frame_samples: u64,
    /// How many samples at the start are not the audio that was encoded.
    pub added_at_start: u64,
    /// The length the file states, in samples, without what was added.
    pub stated: Option<u64>,
    /// How many MP3 frames the file states it has.
    pub frames: Option<u64>,
    /// Bits a second, over the file or of its first frame.
    pub bit_rate: u32,
}

impl Layout {
    /// How many bytes an MP3 frame takes, going by the bit rate.
    fn frame_bytes(&self) -> u64 {
        u64::from(self.bit_rate) * self.frame_samples / (8 * u64::from(self.sample_rate.max(1)))
    }
}

/// Where a run of MP3 frames, one after the other, begin in the file.
#[derive(Debug, Default)]
struct Stretch {
    /// The number of the frame the first place is of.
    first: u64,
    /// For each frame, a place from which the decoder finds it next: its
    /// start, or bytes before it that are no frame.
    places: Vec<u64>,
    /// A place from which the last of them is the first frame found. It
    /// differs from the last place for the first frame of the audio, whose
    /// place takes in frames before it that cannot be decoded.
    last_found_at: u64,
}

impl Stretch {
    /// The number of the frame after the last one noted.
    fn next(&self) -> u64 {
        self.first + self.places.len() as u64
    }

    fn place(&self, frame: u64) -> u64 {
        self.places[(frame - self.first) as usize]
    }

    fn note(&mut self, place: u64, found_at: u64) {
        self.places.push(place);
        self.last_found_at = found_at;
    }
}

/// What looking for a frame in a stretch came to.
enum Reach {
    /// Its place is noted.
    Found,
    /// It is before the stretch, or further beyond it than a seek goes
    /// through the file.
    Far,
    /// The audio ends before it.
    Ended,
}

fn read_at<R: Read + Seek>(source: &mut R, position: u64, length: u64) -> io::Result<Vec<u8>> {
    source.seek(SeekFrom::Start(position))?;
    let mut bytes = Vec::new();
    source.take(length).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Notes the places of the frames after the last one of `stretch`, up to
/// and with `frame`, from their headers. False when the audio ends first:
/// the stretch then holds every frame to the end.
fn walk<R: Read + Seek>(
    source: &mut R,
    layout: &Layout,
    stretch: &mut Stretch,
    frame: u64,
) -> io::Result<bool> {
    // From the last frame noted, which is found again and passed over, or
    // from where the stretch is to begin.
    let (mut at, mut known) = match stretch.places.last() {
        Some(_) => (stretch.last_found_at, true),
        None => (layout.first, false),
    };
    while stretch.next() <= frame {
        let piece = read_at(
            source,
            at,
            (layout.end.saturating_sub(at)).min(PIECE as u64),
        )?;
        if piece.is_empty() {
            return Ok(false);
        }
        let last_piece = at + piece.len() as u64 >= layout.end;
        let mut passed = None;
        for found in nanomp3::frames(&piece) {
            let end = found.offset + found.data.len();
            // A frame near the end of the piece is left for the next one,
            // where what follows it can be seen.
            if !last_piece && end + AHEAD > piece.len() {
                break;
            }
            passed = Some(at + end as u64);
            if found.layer != 3 || found.sample_rate != layout.sample_rate {
                continue;
            }
            if std::mem::take(&mut known) {
                continue;
            }
            let place = at + found.offset as u64;
            stretch.note(place, place);
            if stretch.next() > frame {
                return Ok(true);
            }
        }
        at = match passed {
            Some(passed) => passed,
            None if last_piece => return Ok(false),
            // Nothing but bytes that are no frame: on to the next piece.
            None => at + (piece.len() - AHEAD.min(piece.len() - 1)) as u64,
        };
    }
    Ok(true)
}

/// The audio of an open file.
pub(crate) struct Audio<R> {
    source: R,
    layout: Layout,
    longest_walk: u64,
    decoder: Box<Decoder>,
    /// Bytes of the file from `window_at` on, of which `taken` have been
    /// given to the decoder, and `read_to` is where the next are read from.
    window: Vec<u8>,
    taken: usize,
    window_at: u64,
    read_to: u64,
    /// The number of the MP3 frame the decoder finds next.
    frame: u64,
    /// How many samples are still to be decoded and not given: what was
    /// added at the start, or what comes before a seek's target.
    drop: u64,
    /// The sample given next, counted without what was added at the start.
    position: u64,
    /// The frame decoded last, a value for each channel in turn, and the
    /// part of it still to give.
    decoded: Vec<f32>,
    give_from: usize,
    give_to: usize,
    /// The frames counted from the start of the audio.
    counted: Stretch,
    /// The frames after a place that was worked out, numbered from what
    /// that place was taken to be.
    worked_out: Option<Stretch>,
    /// Whether playing is in the stretch that was worked out.
    on_worked_out: bool,
}

impl<R: Read + Seek> Audio<R> {
    pub fn new(source: R, layout: Layout) -> Self {
        Self {
            source,
            layout,
            longest_walk: LONGEST_WALK,
            decoder: Box::new(Decoder::new()),
            window: Vec::new(),
            taken: 0,
            window_at: layout.first,
            read_to: layout.first,
            frame: 0,
            drop: layout.added_at_start,
            position: 0,
            decoded: vec![0.0; MAX_SAMPLES_PER_FRAME],
            give_from: 0,
            give_to: 0,
            counted: Stretch::default(),
            worked_out: None,
            on_worked_out: false,
        }
    }

    pub fn set_longest_walk(&mut self, bytes: u64) {
        self.longest_walk = bytes;
    }

    /// Whether the position is one worked out from the size, and so near
    /// the truth and not on it.
    pub fn position_is_worked_out(&self) -> bool {
        self.on_worked_out
    }

    /// Starts over at a place in the file, with a decoder that knows
    /// nothing of what came before it.
    fn start_at(&mut self, place: u64) {
        self.window.clear();
        self.taken = 0;
        self.window_at = place;
        self.read_to = place;
        *self.decoder = Decoder::new();
        self.give_from = 0;
        self.give_to = 0;
    }

    /// Sees to it that the decoder has enough to look ahead in, or all
    /// that is left.
    fn fill_window(&mut self) -> io::Result<()> {
        if self.window.len() - self.taken >= AHEAD || self.read_to >= self.layout.end {
            return Ok(());
        }
        self.window.drain(..self.taken);
        self.window_at += self.taken as u64;
        self.taken = 0;
        let wanted = (self.layout.end - self.read_to).min(PIECE as u64);
        let before = self.window.len();
        self.source.seek(SeekFrom::Start(self.read_to))?;
        (&mut self.source)
            .take(wanted)
            .read_to_end(&mut self.window)?;
        match self.window.len() - before {
            // The file is shorter than it was.
            0 => self.read_to = self.layout.end,
            read => self.read_to += read as u64,
        }
        Ok(())
    }

    /// Notes where the frame about to be counted was found.
    fn note(&mut self, found_at: u64) {
        let stretch = match (&mut self.worked_out, self.on_worked_out) {
            (Some(stretch), true) => stretch,
            _ => &mut self.counted,
        };
        if self.frame != stretch.next() {
            return;
        }
        // The first frame of the audio is decoded from where the audio
        // begins: frames before it that cannot be decoded by themselves
        // may hold data it reaches back for.
        let place = if self.frame == 0 && !self.on_worked_out {
            self.layout.first
        } else {
            found_at
        };
        stretch.note(place, found_at);
    }

    /// Decodes the next MP3 frame into `decoded`, in the stream's channels,
    /// and returns how many samples it holds. None at the end of the audio.
    fn next_frame(&mut self) -> io::Result<Option<u64>> {
        let channels = self.layout.channels;
        loop {
            self.fill_window()?;
            let place = self.window_at + self.taken as u64;
            let input = &self.window[self.taken..];
            if input.is_empty() {
                return Ok(None);
            }
            let (used, result) = self.decoder.decode(input, &mut self.decoded);
            self.taken += used;
            let (frame, played) = match result {
                Ok(frame) => (frame, true),
                Err(DecodeError::ReservoirUnavailable(frame) | DecodeError::Corrupt(frame)) => {
                    (frame, false)
                }
                // Bytes that are no frame were passed over.
                Err(_) if used == 0 => return Ok(None),
                Err(_) => continue,
            };
            // A frame of another sample rate is none of this stream's.
            if frame.sample_rate != self.layout.sample_rate {
                continue;
            }
            // Frames at the very start that cannot be decoded, as in a
            // file cut from a longer one, are no part of the audio: it
            // begins with the first frame that can.
            if !played && self.frame == 0 && !self.on_worked_out {
                continue;
            }
            self.note(place);
            self.frame += 1;

            // A frame further on that cannot be decoded, because its data
            // begins in frames that are not there or because it breaks the
            // format's rules, is given as silence: everything after it
            // then stays where it was.
            let samples = if played {
                frame.samples_produced
            } else {
                self.layout.frame_samples as usize
            };
            let values = &mut self.decoded;
            match (played, frame.channels.num(), channels) {
                (false, ..) => values[..samples * channels].fill(0.0),
                // A mono frame in a stereo stream is given in both
                // channels, and a stereo one in a mono stream as their
                // mean.
                (true, 1, 2) => {
                    for sample in (0..samples).rev() {
                        values[2 * sample + 1] = values[sample];
                        values[2 * sample] = values[sample];
                    }
                }
                (true, 2, 1) => {
                    for sample in 0..samples {
                        values[sample] = (values[2 * sample] + values[2 * sample + 1]) / 2.0;
                    }
                }
                _ => {}
            }
            return Ok(Some(samples as u64));
        }
    }

    /// Decodes MP3 frames until one has samples to give. False at the end
    /// of the audio.
    fn decode(&mut self) -> io::Result<bool> {
        loop {
            if self
                .layout
                .stated
                .is_some_and(|length| self.position >= length)
            {
                return Ok(false);
            }
            let Some(samples) = self.next_frame()? else {
                return Ok(false);
            };
            let dropped = self.drop.min(samples);
            self.drop -= dropped;
            let mut given = samples - dropped;
            if let Some(length) = self.layout.stated {
                given = given.min(length - self.position);
            }
            self.position += given;
            self.give_from = dropped as usize * self.layout.channels;
            self.give_to = (dropped + given) as usize * self.layout.channels;
            if given > 0 {
                return Ok(true);
            }
        }
    }

    /// Decodes into `out`, a value for each channel in turn, and returns
    /// how many values were written. `out` holds whole samples.
    pub fn read(&mut self, out: &mut [f32]) -> io::Result<usize> {
        let mut written = 0;
        while written < out.len() {
            if self.give_from == self.give_to && !self.decode()? {
                break;
            }
            let count = (self.give_to - self.give_from).min(out.len() - written);
            out[written..written + count]
                .copy_from_slice(&self.decoded[self.give_from..self.give_from + count]);
            self.give_from += count;
            written += count;
        }
        Ok(written)
    }

    /// Looks for a frame in the counted stretch, or in the one worked out,
    /// going through the file for it when it is not too far beyond.
    fn reach(&mut self, worked_out: bool, frame: u64) -> io::Result<Reach> {
        let stretch = match (&mut self.worked_out, worked_out) {
            (Some(stretch), true) => stretch,
            (None, true) => return Ok(Reach::Far),
            (_, false) => &mut self.counted,
        };
        if frame < stretch.first {
            return Ok(Reach::Far);
        }
        if frame < stretch.next() {
            return Ok(Reach::Found);
        }
        let beyond = frame + 1 - stretch.next();
        if beyond.saturating_mul(self.layout.frame_bytes()) > self.longest_walk {
            return Ok(Reach::Far);
        }
        if walk(&mut self.source, &self.layout, stretch, frame)? {
            Ok(Reach::Found)
        } else {
            Ok(Reach::Ended)
        }
    }

    /// Starts decoding far enough before a frame of a stretch for the
    /// frame to come out as it does when everything before it was played.
    fn start_before(&mut self, worked_out: bool, frame: u64, within: u64) {
        let stretch = match (&self.worked_out, worked_out) {
            (Some(stretch), true) => stretch,
            _ => &self.counted,
        };
        // The frames that settle the decoder's state, and before them
        // enough frames to hold all the data a frame can reach back for.
        let settled = frame.saturating_sub(SETTLING_FRAMES).max(stretch.first);
        let mut from = settled;
        while from > stretch.first
            && stretch.place(settled) - stretch.place(from)
                < RESERVOIR + FRAME_OVERHEAD * (settled - from)
        {
            from -= 1;
        }
        let place = stretch.place(from);
        self.on_worked_out = worked_out;
        self.start_at(place);
        self.frame = from;
        self.drop = (frame - from) * self.layout.frame_samples + within;
    }

    /// Goes to the end of the audio: nothing more is given.
    fn start_at_the_end(&mut self) {
        self.start_at(self.layout.end);
        self.drop = 0;
    }

    /// Moves to a sample, counted from the first one played, and returns
    /// the sample reached.
    pub fn seek(&mut self, sample: u64) -> io::Result<u64> {
        let frame_samples = self.layout.frame_samples;
        let mut sample = self
            .layout
            .stated
            .map_or(sample, |length| sample.min(length));
        let added = self.layout.added_at_start;
        let frame = (sample + added) / frame_samples;
        let within = (sample + added) % frame_samples;

        // Where the audio begins is known once its first frame has been
        // decoded, which a seek before anything was played sees to.
        if self.counted.places.is_empty() {
            self.on_worked_out = false;
            self.start_at(self.layout.first);
            self.frame = 0;
            self.next_frame()?;
        }

        match self.reach(false, frame)? {
            Reach::Found => self.start_before(false, frame, within),
            // Every frame is counted now, so the length is known.
            Reach::Ended => {
                sample = (self.counted.next() * frame_samples).saturating_sub(added);
                self.on_worked_out = false;
                self.start_at_the_end();
            }
            Reach::Far => match self.reach(true, frame)? {
                Reach::Found => self.start_before(true, frame, within),
                Reach::Ended => {
                    self.on_worked_out = true;
                    self.start_at_the_end();
                }
                Reach::Far => self.work_out(frame, within),
            },
        }
        self.position = sample;
        Ok(sample)
    }

    /// Starts decoding at where a frame is worked out to be from the size
    /// of the file, some frames before it.
    fn work_out(&mut self, frame: u64, within: u64) {
        let layout = self.layout;
        let run_up = RUN_UP_FRAMES.min(frame);
        let first = frame - run_up;
        let bytes = layout.end.saturating_sub(layout.first);
        let into = match layout.frames {
            // The frames are taken to be spread evenly over the file.
            Some(frames) if frames > 0 => {
                let into = u128::from(bytes) * u128::from(first) / u128::from(frames);
                u64::try_from(into).unwrap_or(bytes)
            }
            _ => first.saturating_mul(layout.frame_bytes()),
        };
        self.start_at(layout.first + into.min(bytes));
        self.worked_out = Some(Stretch {
            first,
            ..Stretch::default()
        });
        self.on_worked_out = true;
        self.frame = first;
        self.drop = run_up * layout.frame_samples + within;
    }
}
