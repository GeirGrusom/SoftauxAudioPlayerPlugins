//! Decoding a stream frame after frame, seeking in it, and getting past
//! damage.

use std::io::{ErrorKind, Read, Seek, SeekFrom};

use crate::Error;
use crate::frame::{
    Block, FrameError, FrameHeader, MAX_HEADER_LENGTH, decode_frame, parse_frame_header,
};
use crate::metadata::{Metadata, read_metadata};

/// How much is asked of the source at a time while decoding audio.
const READ_CHUNK: usize = 64 * 1024;

/// A seek narrows the part of the file its target is in by halving until
/// the part is no larger than this, and decodes its way through the rest.
const SEEK_SCAN: u64 = 2 * READ_CHUNK as u64;

/// The longest run of silence handed out as one block.
const SILENCE_BLOCK: u64 = 4096;

/// How many times, looking for the next frame after damage, a frame header
/// that checks out may be followed by something that is not a frame before
/// the rest of the file is given up. Damage by chance gives a handful in a
/// long file; a file made to have one every few bytes would otherwise cost a
/// frame's decoding each.
const FALSE_STARTS_ALLOWED: usize = 1000;

/// What the number in a frame's header counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Numbering {
    /// The frame's first sample.
    Samples,
    /// The frame among the frames, each of which holds this many samples
    /// but the last.
    Frames { block_size: u32 },
}

/// A place where audio could not be decoded and silence was given instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Damage {
    /// The first sample of the silence.
    pub sample: u64,
    /// How many samples of silence.
    pub samples: u64,
    /// What was wrong with the stream there.
    pub reason: String,
}

/// An open FLAC stream.
pub struct Reader<R> {
    source: R,
    metadata: Metadata,
    /// A piece of the stream. The bytes from `consumed` on are yet to be
    /// decoded.
    window: Vec<u8>,
    consumed: usize,
    /// Where in the file the window starts.
    window_offset: u64,
    /// True once the source has reported its end.
    ended: bool,
    /// The largest window a frame may ask for before it is taken as invalid.
    window_limit: usize,
    /// The most bytes the window has held.
    peak_buffered: usize,
    block: Block,
    /// True when `block` holds a block that has not been handed out: the
    /// one a seek ended in.
    held: bool,
    /// The sample that follows the last block handed out or held.
    position: u64,
    /// Samples of silence still to hand out before the frame in the window.
    gap: u64,
    /// True when nothing more can be decoded: the stream ended, or what is
    /// left of it is not frames.
    finished: bool,
    /// What the stream's frame numbers count, and whether that has been
    /// seen from two frames or only taken from the first.
    numbering: Option<Numbering>,
    numbering_sure: bool,
    damage: Vec<Damage>,
}

impl<R: Read + Seek> Reader<R> {
    /// Reads the metadata and stops at the first frame. No audio is read.
    pub fn open(mut source: R) -> Result<Self, Error> {
        let metadata = read_metadata(&mut source)?;
        let info = &metadata.stream_info;
        // Twice what the largest block would take stored as it is, which no
        // sensible encoder exceeds, and room for a header.
        let stored = info.channels as usize
            * info.max_block_size as usize
            * (info.bits_per_sample as usize / 8 + 1);
        let window_limit = 2 * stored + READ_CHUNK;
        let first_frame = metadata.first_frame;
        Ok(Self {
            source,
            metadata,
            window: Vec::new(),
            consumed: 0,
            window_offset: first_frame,
            ended: false,
            window_limit,
            peak_buffered: 0,
            block: Block::default(),
            held: false,
            position: 0,
            gap: 0,
            finished: false,
            numbering: None,
            numbering_sure: false,
            damage: Vec::new(),
        })
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    /// The sample the next block starts at.
    pub fn position(&self) -> u64 {
        if self.held {
            self.block.first_sample()
        } else {
            self.position
        }
    }

    /// Gives the source back.
    pub fn into_inner(self) -> R {
        self.source
    }

    /// The places where silence was given for audio that could not be
    /// decoded, since this was last asked.
    pub fn take_damage(&mut self) -> Vec<Damage> {
        std::mem::take(&mut self.damage)
    }

    /// The most bytes of the stream that have been held in memory at once.
    pub fn peak_buffered(&self) -> usize {
        self.peak_buffered
    }

    /// The most bytes of the stream that are ever held in memory at once,
    /// whatever the stream holds: what a frame may take by the stream
    /// information, and one piece read past it.
    pub fn buffer_limit(&self) -> usize {
        self.window_limit + READ_CHUNK
    }

    fn available(&self) -> usize {
        self.window.len() - self.consumed
    }

    /// Empties the window and continues reading at `position` in the file.
    fn load_at(&mut self, position: u64) -> Result<(), Error> {
        self.source.seek(SeekFrom::Start(position))?;
        self.window.clear();
        self.consumed = 0;
        self.window_offset = position;
        self.ended = false;
        self.held = false;
        self.gap = 0;
        self.finished = false;
        Ok(())
    }

    /// Reads one more piece of the source into the window. Sets `ended` when
    /// there is no more.
    fn read_more(&mut self) -> Result<(), Error> {
        if self.consumed > 0 {
            self.window.drain(..self.consumed);
            self.window_offset += self.consumed as u64;
            self.consumed = 0;
        }
        let filled = self.window.len();
        self.window.resize(filled + READ_CHUNK, 0);
        let read = loop {
            match self.source.read(&mut self.window[filled..]) {
                Ok(read) => break read,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => {
                    self.window.truncate(filled);
                    return Err(error.into());
                }
            }
        };
        self.window.truncate(filled + read);
        self.peak_buffered = self.peak_buffered.max(self.window.len());
        self.ended = read == 0;
        Ok(())
    }

    /// Takes in what a frame decoded in its place says about how the stream
    /// numbers its frames.
    fn learn_numbering(&mut self, header: &FrameHeader) {
        if header.variable_block_size {
            self.numbering = Some(Numbering::Samples);
            self.numbering_sure = true;
            return;
        }
        match self.numbering {
            None if self.position == 0 && header.number == 0 => {
                self.numbering = Some(Numbering::Frames {
                    block_size: header.block_size,
                });
            }
            // The second frame settles it. A stream not marked as having a
            // variable block size numbers its frames, unless an old encoder
            // wrote it and counted samples: its second frame then carries
            // the size of its first.
            Some(Numbering::Frames { block_size })
                if !self.numbering_sure && self.position == u64::from(block_size) =>
            {
                if header.number == self.position && header.number != 1 {
                    self.numbering = Some(Numbering::Samples);
                }
                self.numbering_sure = true;
            }
            _ => {}
        }
    }

    /// The first sample of a frame, from its header.
    fn first_sample_of(&self, header: &FrameHeader) -> u64 {
        if header.variable_block_size {
            return header.number;
        }
        let info = &self.metadata.stream_info;
        // Before any frame has been decoded in its place the stream
        // information is gone by: one block size means frames are counted.
        let numbering = self
            .numbering
            .unwrap_or(if info.min_block_size == info.max_block_size {
                Numbering::Frames {
                    block_size: info.min_block_size,
                }
            } else {
                Numbering::Samples
            });
        match numbering {
            Numbering::Samples => header.number,
            Numbering::Frames { block_size } => header.number.saturating_mul(u64::from(block_size)),
        }
    }

    /// Decodes the next frame. None at the end of the audio.
    ///
    /// Where the stream is damaged, silence is given for the samples that
    /// cannot be decoded and the audio after them follows at its own
    /// position; [`Reader::take_damage`] says where. When nothing more of the
    /// stream can be decoded, that is an error once, and the end after it.
    pub fn next_block(&mut self) -> Result<Option<&Block>, Error> {
        if self.held {
            self.held = false;
            return Ok(Some(&self.block));
        }
        let total = self.metadata.stream_info.total_samples;
        if self.finished || total.is_some_and(|total| self.position >= total) {
            return Ok(None);
        }
        // A frame may not run past the length the stream states.
        let left = total.map_or(u64::MAX, |total| total - self.position);
        if self.gap == 0 && !self.decode_next(total)? {
            return Ok(None);
        }
        let length = if self.gap > 0 {
            let length = self.gap.min(SILENCE_BLOCK).min(left);
            self.gap -= length;
            self.block
                .silence(self.metadata.stream_info.channels as usize, length as usize);
            length
        } else {
            (self.block.len() as u64).min(left)
        };
        self.block.place(self.position, length as usize);
        self.position += length;
        Ok(Some(&self.block))
    }

    /// Gets the next audio ready: a frame decoded into the block, or a gap
    /// to fill with silence before the frame that follows it. False at the
    /// end of the stream.
    fn decode_next(&mut self, total: Option<u64>) -> Result<bool, Error> {
        loop {
            if self.available() < MAX_HEADER_LENGTH && !self.ended {
                self.read_more()?;
                continue;
            }
            if self.available() == 0 {
                self.finished = true;
                return match total {
                    Some(total) => Err(Error::Invalid(format!(
                        "the file ends at sample {} of {total}",
                        self.position
                    ))),
                    None => Ok(false),
                };
            }
            let data = &self.window[self.consumed..];
            let reason = match decode_frame(data, &self.metadata.stream_info, &mut self.block) {
                Ok(header) => {
                    self.learn_numbering(&header);
                    let first = self.first_sample_of(&header);
                    if first == self.position {
                        self.consumed += header.length;
                        return Ok(true);
                    }
                    if first > self.position && total.is_none_or(|total| first < total) {
                        // Frames are missing before this one, which stays
                        // where it is until the silence has been given.
                        self.open_gap(first, "frames are missing from the file");
                        return Ok(true);
                    }
                    // A frame from earlier in the stream, or from beyond
                    // its end: not what comes next.
                    self.consumed += header.length;
                    continue;
                }
                Err((FrameError::NeedMore, _))
                    if !self.ended && self.available() < self.window_limit =>
                {
                    self.read_more()?;
                    continue;
                }
                Err((FrameError::NeedMore, _)) if self.ended => "the file ends inside a frame",
                Err((FrameError::NeedMore, _)) => "a frame is larger than a frame can be",
                Err((FrameError::Invalid(reason), _)) => reason,
            };

            // What is here is not a frame. The next one is looked for, and
            // what lies between is lost.
            let from = self.consumed + 1;
            let found = self.scan(from, u64::MAX, FALSE_STARTS_ALLOWED)?;
            let next = found.map(|(_, header)| self.first_sample_of(&header));
            match next {
                Some(first) if first > self.position && total.is_none_or(|total| first < total) => {
                    self.open_gap(first, reason);
                    return Ok(true);
                }
                // The frame found is in the window; the loop takes it from
                // there, in its place or not.
                Some(_) => {}
                None => {
                    self.finished = true;
                    return Err(Error::Invalid(format!(
                        "no frame can be read after sample {}: {reason}",
                        self.position
                    )));
                }
            }
        }
    }

    /// Notes that the samples up to `next_frame` are lost, to be given as
    /// silence.
    fn open_gap(&mut self, next_frame: u64, reason: &str) {
        self.gap = next_frame - self.position;
        self.damage.push(Damage {
            sample: self.position,
            samples: self.gap,
            reason: reason.to_owned(),
        });
    }

    /// Goes back to the first frame.
    pub fn rewind(&mut self) -> Result<(), Error> {
        self.load_at(self.metadata.first_frame)?;
        self.position = 0;
        Ok(())
    }

    /// Repositions so that the next block starts at `sample`, and returns
    /// the sample reached: `sample`, or the end of the audio when `sample`
    /// is at or beyond it.
    pub fn seek(&mut self, sample: u64) -> Result<u64, Error> {
        let total = self.metadata.stream_info.total_samples;
        if let Some(total) = total
            && sample >= total
        {
            self.load_at(self.metadata.size)?;
            self.position = total;
            return Ok(total);
        }
        // Without a frame to start from, or with one that turns out to lie
        // past the target (a seek table that is wrong), the frames are gone
        // through from the first.
        if !self.narrow_to(sample)? || self.position > sample {
            self.rewind()?;
        }
        self.decode_up_to(sample)
    }

    /// Decodes on from where the reader is until the block that holds
    /// `sample`, which is held with its samples before `sample` dropped.
    /// Returns the sample reached.
    fn decode_up_to(&mut self, sample: u64) -> Result<u64, Error> {
        loop {
            let Some(block) = self.next_block()? else {
                // The audio ended before the sample: a stream of unknown
                // length, asked for a place beyond its end.
                return Ok(self.position);
            };
            let first = block.first_sample();
            if sample < first + block.len() as u64 {
                self.block.skip(sample.saturating_sub(first) as usize);
                self.held = true;
                return Ok(self.block.first_sample());
            }
        }
    }

    /// Makes sure of what the stream's frame numbers count, from its first
    /// two frames. False when the stream has no frame to tell by.
    fn settle_numbering(&mut self) -> Result<bool, Error> {
        if self.numbering_sure {
            return Ok(true);
        }
        let (first_frame, size) = (self.metadata.first_frame, self.metadata.size);
        let Some((_, first)) = self.find_frame(first_frame, size)? else {
            return Ok(false);
        };
        let numbering = if first.variable_block_size {
            Numbering::Samples
        } else {
            let second = loop {
                let after = self.consumed + first.length;
                if self.window.len() < after + MAX_HEADER_LENGTH && !self.ended {
                    self.read_more()?;
                    continue;
                }
                break self
                    .window
                    .get(after..)
                    .and_then(|bytes| parse_frame_header(bytes).ok());
            };
            match second {
                // As in `learn_numbering`.
                Some(second)
                    if second.number != 1 && second.number == u64::from(first.block_size) =>
                {
                    Numbering::Samples
                }
                _ => Numbering::Frames {
                    block_size: first.block_size,
                },
            }
        };
        self.numbering = Some(numbering);
        self.numbering_sure = true;
        Ok(true)
    }

    /// Leaves the reader at a frame that starts at or before `sample`, as
    /// close to it as halving the file gets. False when the stream has no
    /// frame to start from.
    fn narrow_to(&mut self, sample: u64) -> Result<bool, Error> {
        if !self.settle_numbering()? {
            return Ok(false);
        }
        let (first_frame, size) = (self.metadata.first_frame, self.metadata.size);

        // The seek table bounds the part of the file the target is in.
        let (mut low, mut high) = (first_frame, size);
        for point in &self.metadata.seek_table {
            let Some(offset) = first_frame.checked_add(point.offset) else {
                continue;
            };
            if offset >= size {
                continue;
            }
            if point.sample <= sample {
                low = low.max(offset);
            } else {
                high = high.min(offset);
            }
        }
        if low >= high {
            // A table that contradicts itself is not gone by.
            (low, high) = (first_frame, size);
        }

        while high - low > SEEK_SCAN {
            let middle = low + (high - low) / 2;
            match self.find_frame(middle, high)? {
                Some((position, header)) if self.first_sample_of(&header) <= sample => {
                    low = position;
                }
                // The frame after the middle starts past the target, or
                // there is none: the target's frame starts before the middle.
                _ => high = middle,
            }
        }

        let Some((_, header)) = self.find_frame(low, size)? else {
            return Ok(false);
        };
        // The frame found is in the window, the next to be decoded.
        self.position = self.first_sample_of(&header);
        Ok(true)
    }

    /// Looks for the first frame that starts at or after `from` in the file
    /// and before `until`. See [`Reader::scan`].
    fn find_frame(&mut self, from: u64, until: u64) -> Result<Option<(u64, FrameHeader)>, Error> {
        self.load_at(from)?;
        self.scan(0, until, usize::MAX)
    }

    /// Looks through the window from `index` on, reading on as needed, for
    /// the first frame that starts before `until` in the file, and returns
    /// where it starts with its header. A frame is one that decodes whole
    /// with both checksums right, so that bytes in the audio that look like
    /// the start of a frame are passed over; after `false_starts_allowed`
    /// of those whose header checks out, the search is given up. The window
    /// is left with the frame the next to be decoded; what was before it is
    /// let go of.
    fn scan(
        &mut self,
        mut index: usize,
        until: u64,
        false_starts_allowed: usize,
    ) -> Result<Option<(u64, FrameHeader)>, Error> {
        let mut false_starts = 0;
        loop {
            // The two bytes a frame starts with are looked for from `index`.
            let candidate = self
                .window
                .get(index..)
                .unwrap_or_default()
                .windows(2)
                .position(|pair| pair[0] == 0xff && pair[1] & 0xfe == 0xf8)
                .map(|found| index + found);
            let Some(candidate) = candidate else {
                // The last byte may be the first of the two.
                let searched = self
                    .window
                    .len()
                    .saturating_sub(1)
                    .max(index)
                    .min(self.window.len());
                if self.ended || self.window_offset + searched as u64 >= until {
                    self.consumed = self.window.len();
                    return Ok(None);
                }
                self.consumed = searched;
                self.read_more()?;
                index = 0;
                continue;
            };
            if self.window_offset + candidate as u64 >= until {
                return Ok(None);
            }
            match decode_frame(
                &self.window[candidate..],
                &self.metadata.stream_info,
                &mut self.block,
            ) {
                Ok(header) => {
                    self.consumed = candidate;
                    return Ok(Some((self.window_offset + candidate as u64, header)));
                }
                Err((FrameError::NeedMore, _))
                    if !self.ended && self.window.len() - candidate < self.window_limit =>
                {
                    self.consumed = candidate;
                    self.read_more()?;
                    index = 0;
                }
                // Not a frame, or one cut off by the end of the file.
                Err((_, header)) => {
                    if header.is_some() {
                        false_starts += 1;
                        if false_starts > false_starts_allowed {
                            self.consumed = self.window.len();
                            return Ok(None);
                        }
                    }
                    index = candidate + 1;
                }
            }
        }
    }
}
