//! An Opus file: the stream's headers, its length, and its audio without
//! what the encoder added at either end (RFC 7845).

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};

use softaux_ogg::{Event, Packet, Packets};

use crate::head::{self, Head};
use crate::packets::{MOST_FRAMES, PacketDecoder, SAMPLE_RATE, packet_frames};
use crate::tags::{self, Tags};
use crate::{Error, Info, Picture, Tag};

/// What an Ogg file begins with.
const OGG: &[u8; 4] = b"OggS";

/// How much of the start of a file `probe` reads. The first page of an
/// Opus file is shorter than this.
const PROBED: u64 = 4096;

/// How much of the end of a file is read at first to find its last page.
/// A page is at most 65,307 bytes, so a file whose end is whole has one
/// in this.
const TAIL: u64 = 128 * 1024;

/// The largest packet that is read: the tags, with the pictures in them.
/// A larger one is passed over, and the file plays without its tags.
const MOST_PACKET_BYTES: usize = 16 * 1024 * 1024;

/// How many frames before the one asked for a seek begins to decode at:
/// a second. An Opus decoder builds on what it decoded before, and RFC
/// 7845 (section 4.6) asks for 80 ms or more. After 80 ms, of 399 seeks in
/// a song 26 were more than a hundredth of full scale from the same file
/// decoded from its start; after a second all 399 were the same to the
/// bit. A second of decoding costs a few milliseconds.
const PRE_ROLL: u64 = 48_000;

/// A seek halves the part of the file its page is in until the part is no
/// larger than this, and reads its way through the rest.
const SEEK_SCAN: u64 = 128 * 1024;

/// The most packets taken for those of one page. A page holds at most 255;
/// the limit is for a file whose pages say nothing of where they end.
const MOST_PACKETS_IN_A_PAGE: usize = 1024;

/// Whether the source holds an Opus file: an Ogg file whose first packet
/// is an Opus header. Reads at most 4 KiB from its start.
pub fn probe<R: Read + Seek>(source: &mut R) -> std::io::Result<bool> {
    source.seek(SeekFrom::Start(0))?;
    let mut start = Vec::new();
    source.take(PROBED).read_to_end(&mut start)?;
    if !start.starts_with(OGG) {
        return Ok(false);
    }
    // An error here is of the bytes read and not of the source.
    Ok(matches!(
        Packets::new(start.as_slice()).next_event(),
        Ok(Some(Event::Packet(packet))) if packet.data.starts_with(head::MAGIC)
    ))
}

/// An open Opus file.
pub struct OpusFile<R> {
    packets: Packets<R>,
    decoder: PacketDecoder,
    info: Info,
    tags: Tags,
    channels: usize,
    gain: f32,
    /// False when the file was opened for what it says of itself only.
    audio: bool,
    /// The place in time, as the file's pages count it, of the first frame
    /// the decoder gives. Nought but in a file cut from a longer stream.
    first_granule: u64,
    /// How many frames have been decoded, or stood in for, since the
    /// stream's start.
    decoded: u64,
    /// The frames from this one to before `play_until`, counted as
    /// `decoded` is, are played. The ones before are what the encoder put
    /// first, and the ones after are what it filled its last packet with.
    play_from: u64,
    play_until: u64,
    /// Frames of silence to give before the next packet: the length of
    /// what was lost before it.
    silence: u64,
    /// Frames of the next packets to leave out: ones the file holds twice.
    overlap: u64,
    /// True after pages were lost, until the place of what follows is
    /// known.
    lost: bool,
    /// The number of the stream in the file.
    serial: u32,
    /// How large the file is.
    size: u64,
    /// The packets of the page being decoded.
    page: VecDeque<Packet>,
    /// A packet that was read to see where it is, and belongs to the next
    /// page that is taken.
    read_ahead: Option<Packet>,
    /// Frames that are ready to be given, and how much of them has been.
    ready: Vec<f32>,
    given: usize,
}

/// The packets of one page, as far as the file says where a page ends.
struct PageOfPackets {
    packets: VecDeque<Packet>,
    /// The page's place in time: of the end of its last packet.
    granule: Option<u64>,
    /// True for the stream's last page.
    last: bool,
    /// True when pages were lost before this one.
    after_gap: bool,
}

impl PageOfPackets {
    /// The place in time of the page's first frame. None for the last
    /// page, whose place is that of the end of the audio and not of its
    /// last packet, and for a page whose place is before its own length.
    fn start(&self) -> Option<u64> {
        let frames: usize = self
            .packets
            .iter()
            .filter_map(|packet| packet_frames(&packet.data))
            .sum();
        self.granule
            .filter(|_| !self.last)?
            .checked_sub(frames as u64)
    }
}

fn next_page<R: Read>(
    packets: &mut Packets<R>,
    read_ahead: &mut Option<Packet>,
) -> Result<Option<PageOfPackets>, Error> {
    let mut page = PageOfPackets {
        packets: VecDeque::new(),
        granule: None,
        last: false,
        after_gap: false,
    };
    while page.packets.len() < MOST_PACKETS_IN_A_PAGE {
        let event = match read_ahead.take() {
            Some(packet) => Some(Event::Packet(packet)),
            None => packets.next_event()?,
        };
        match event {
            Some(Event::Packet(packet)) => {
                page.granule = packet.granule;
                page.last = packet.last;
                page.packets.push_back(packet);
                if page.granule.is_some() {
                    break;
                }
            }
            Some(Event::Gap(_)) => page.after_gap = true,
            // A packet too large to be audio: what it held is lost.
            Some(Event::TooLarge(_)) => page.after_gap = true,
            None => break,
        }
    }
    Ok((!page.packets.is_empty()).then_some(page))
}

/// The place in time of the last page of the stream, looking at the end
/// of the file and at more of it only when no page of the stream is there.
fn last_granule<R: Read + Seek>(
    packets: &mut Packets<R>,
    serial: u32,
    size: u64,
) -> Result<Option<u64>, Error> {
    let mut tail = TAIL;
    loop {
        let from = size.saturating_sub(tail);
        let pages = packets.pages();
        pages.jump(from)?;
        let mut last = None;
        while let Some(page) = pages.next_page()? {
            if page.serial == serial && page.granule.is_some() {
                last = page.granule;
            }
        }
        if last.is_some() || from == 0 {
            return Ok(last);
        }
        tail = tail.saturating_mul(4);
    }
}

impl<R: Read + Seek> OpusFile<R> {
    /// Opens a file. With `tags_only`, for what it says of itself: its
    /// audio cannot be read.
    ///
    /// The headers, the first page of audio and the end of the file are
    /// read, and no audio is decoded.
    pub fn open(mut source: R, tags_only: bool) -> Result<Self, Error> {
        let size = source.seek(SeekFrom::End(0))?;
        source.seek(SeekFrom::Start(0))?;
        let mut start = Vec::new();
        source.by_ref().take(4).read_to_end(&mut start)?;
        if start != OGG {
            return Err(Error::Unsupported("the file is not an Ogg file".into()));
        }

        let mut packets = Packets::new(source).with_packet_limit(MOST_PACKET_BYTES);
        packets.jump(0)?;
        let head = Self::head(&mut packets)?;
        // The end is looked at before anything more is read, since looking
        // there loses the place here.
        let serial = packets.serial().unwrap_or_default();
        let end = last_granule(&mut packets, serial, size)?;
        let (tags, first) = Self::first_page(&mut packets)?;
        let tags = tags
            .map(|packet| tags::read(&packet.data))
            .unwrap_or_default();

        let first_granule = first.as_ref().and_then(PageOfPackets::start).unwrap_or(0);
        let pre_skip = u64::from(head.pre_skip);
        let frames = end
            .unwrap_or(0)
            .saturating_sub(first_granule)
            .saturating_sub(pre_skip);
        let decoder = PacketDecoder::new(&head.layout).map_err(|_| {
            Error::Invalid("the Opus header's table of channels fits no Opus stream".into())
        })?;
        let channels = head.layout.mapping.len();
        let bit_rate = (u128::from(size) * 8 * u128::from(SAMPLE_RATE))
            .checked_div(u128::from(frames))
            .map_or(0, |rate| u32::try_from(rate).unwrap_or(u32::MAX));

        Ok(Self {
            packets,
            decoder,
            info: Info {
                channels: channels as u32,
                frames,
                bit_rate,
            },
            tags,
            channels,
            gain: head.gain,
            audio: !tags_only,
            first_granule,
            decoded: 0,
            play_from: pre_skip,
            play_until: pre_skip + frames,
            silence: 0,
            overlap: 0,
            lost: false,
            serial,
            size,
            page: first.map(|page| page.packets).unwrap_or_default(),
            read_ahead: None,
            ready: Vec::with_capacity(MOST_FRAMES * channels),
            given: 0,
        })
    }

    /// Goes to the start of the file and past its headers, and gives the
    /// first page of audio.
    fn first_page(
        packets: &mut Packets<R>,
    ) -> Result<(Option<Packet>, Option<PageOfPackets>), Error> {
        packets.jump(0)?;
        Self::head(packets)?;
        // The second packet is the tags. If it is lost, what stands there
        // is audio.
        let mut first = next_page(packets, &mut None)?;
        let mut tags = None;
        if let Some(page) = &mut first
            && page
                .packets
                .front()
                .is_some_and(|packet| packet.data.starts_with(tags::MAGIC))
        {
            tags = page.packets.pop_front();
            if page.packets.is_empty() {
                first = next_page(packets, &mut None)?;
            }
        }
        Ok((tags, first))
    }

    /// Reads the stream's first packet, which must be the Opus header.
    fn head(packets: &mut Packets<R>) -> Result<Head, Error> {
        match packets.next_event()? {
            Some(Event::Packet(packet)) => head::parse(&packet.data),
            _ => Err(Error::Invalid(
                "the Ogg file's first page holds no whole packet".into(),
            )),
        }
    }

    pub fn info(&self) -> Info {
        self.info
    }

    /// The tags, in the order the file has them, under the player's
    /// standard keys where there is one. Opus's own loudness tags are
    /// given as ReplayGain.
    pub fn tags(&self) -> &[Tag] {
        &self.tags.tags
    }

    pub fn pictures(&self) -> &[Picture] {
        &self.tags.pictures
    }

    /// Decodes into `out`, one value for each channel in turn, and returns
    /// how many values were written: a whole number of frames. Nothing at
    /// the end of the audio.
    ///
    /// The frames the encoder added at the start and the end are left out.
    /// A packet that cannot be decoded, and what lost pages held, is given
    /// as silence of its length, so that what follows stays where it was.
    pub fn read(&mut self, out: &mut [f32]) -> Result<usize, Error> {
        if !self.audio {
            return Err(tags_only());
        }
        let whole = out.len() - out.len() % self.channels;
        let out = &mut out[..whole];
        let mut written = 0;
        while written < out.len() {
            if self.given == self.ready.len() && !self.decode_more()? {
                break;
            }
            let count = (self.ready.len() - self.given).min(out.len() - written);
            out[written..written + count]
                .copy_from_slice(&self.ready[self.given..self.given + count]);
            self.given += count;
            written += count;
        }
        Ok(written)
    }

    /// Moves to a frame, counted from the first one played, and returns
    /// the frame reached: the one asked for, or the length when the frame
    /// is beyond it.
    ///
    /// The page is found by halving the file. Decoding begins a second or
    /// more before the frame, or at the start of the file, and what comes
    /// before the frame is not given: an Opus decoder builds on what it
    /// decoded before, and by then gives what it would have had it
    /// decoded everything, or very nearly.
    pub fn seek(&mut self, frame: u64) -> Result<u64, Error> {
        if !self.audio {
            return Err(tags_only());
        }
        let frame = frame.min(self.info.frames);
        // Counted as `decoded` is.
        let target = self.play_from_start() + frame;

        let from = match target.checked_sub(PRE_ROLL) {
            Some(latest) => self.page_ending_by(latest)?,
            None => None,
        };
        self.page.clear();
        self.read_ahead = None;
        match from {
            Some((offset, decoded)) => {
                // From the page itself, so that a packet that begins in it
                // and ends in the next is read whole. Its own packets end
                // by where decoding begins, and are passed over.
                self.packets.jump(offset)?;
                self.lost = false;
                loop {
                    match self.packets.next_event()? {
                        Some(Event::Packet(packet))
                            if packet.page_offset <= offset
                                || packet.data.starts_with(tags::MAGIC) => {}
                        Some(Event::Packet(packet)) => {
                            self.read_ahead = Some(packet);
                            break;
                        }
                        Some(_) => self.lost = true,
                        None => break,
                    }
                }
                self.decoded = decoded;
            }
            None => {
                self.page = Self::first_page(&mut self.packets)?
                    .1
                    .map(|page| page.packets)
                    .unwrap_or_default();
                self.lost = false;
                self.decoded = 0;
            }
        }
        self.decoder.reset();
        self.silence = 0;
        self.overlap = 0;
        self.ready.clear();
        self.given = 0;
        self.play_from = target;
        Ok(frame)
    }

    /// Where the first frame that is played is, counted as `decoded` is.
    fn play_from_start(&self) -> u64 {
        self.play_until - self.info.frames
    }

    /// The last page of the stream that ends at or before frame `latest`,
    /// counted as `decoded` is: where in the file it begins, and the frame
    /// it ends before. None when there is no such page.
    fn page_ending_by(&mut self, latest: u64) -> Result<Option<(u64, u64)>, Error> {
        let (serial, first_granule) = (self.serial, self.first_granule);
        // The frame a page of the stream ends before, when it is at or
        // before `latest`. The header pages of a file cut from a longer
        // stream are before its first frame, and are not counted.
        let ends_by = |granule: u64| {
            granule
                .checked_sub(first_granule)
                .filter(|&end| end <= latest)
        };
        let pages = self.packets.pages();
        let mut best = None;
        let (mut low, mut high) = (0, self.size);
        while high - low > SEEK_SCAN {
            let middle = low + (high - low) / 2;
            pages.jump(middle)?;
            // The first page of the stream from the middle on that says
            // where it is.
            let mut found = None;
            while let Some(page) = pages.next_page()? {
                if page.offset >= high {
                    break;
                }
                if page.serial == serial
                    && let Some(granule) = page.granule
                {
                    found = Some((page.offset, granule));
                    break;
                }
            }
            match found {
                Some((offset, granule)) => match ends_by(granule) {
                    Some(end) => {
                        best = Some((offset, end));
                        low = pages.offset();
                    }
                    // A header page of a cut file: the audio is further on.
                    None if granule < first_granule => low = pages.offset(),
                    None => high = middle,
                },
                None => high = middle,
            }
        }
        pages.jump(low)?;
        while let Some(page) = pages.next_page()? {
            if page.offset >= high {
                break;
            }
            if page.serial == serial
                && let Some(granule) = page.granule
            {
                match ends_by(granule) {
                    Some(end) => best = Some((page.offset, end)),
                    // A header page of a cut file: the audio is further on.
                    None if granule < first_granule => {}
                    None => break,
                }
            }
        }
        Ok(best)
    }

    /// Fills `ready` with the next frames that are played. False at the
    /// end of the audio.
    fn decode_more(&mut self) -> Result<bool, Error> {
        self.ready.clear();
        self.given = 0;
        while self.ready.is_empty() {
            if self.decoded >= self.play_until {
                return Ok(false);
            }
            if self.silence > 0 {
                let frames = self.silence.min(MOST_FRAMES as u64);
                self.silence -= frames;
                self.stand_in(frames as usize);
            } else if let Some(packet) = self.page.pop_front() {
                self.decode(&packet.data);
            } else if !self.turn_page()? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Takes the next page's packets, and works out how much is missing
    /// before them when pages were lost.
    fn turn_page(&mut self) -> Result<bool, Error> {
        let Some(page) = next_page(&mut self.packets, &mut self.read_ahead)? else {
            return Ok(false);
        };
        self.lost |= page.after_gap;
        if self.lost
            && let Some(start) = page
                .start()
                .and_then(|start| start.checked_sub(self.first_granule))
        {
            self.silence = start.saturating_sub(self.decoded);
            self.overlap = self.decoded.saturating_sub(start);
            self.lost = false;
        }
        self.page = page.packets;
        Ok(true)
    }

    /// Decodes a packet, and readies those of its frames that are played.
    fn decode(&mut self, packet: &[u8]) {
        let samples = match self.decoder.decode(packet) {
            Ok(samples) => samples,
            Err(_) => {
                // Silence of the length the packet says it has. If it does
                // not say, the next page tells where the audio is.
                match packet_frames(packet) {
                    Some(frames) => self.stand_in(frames),
                    None => self.lost = true,
                }
                return;
            }
        };
        let frames = samples.len() / self.channels;
        let left_out = self.overlap.min(frames as u64) as usize;
        self.overlap -= left_out as u64;
        let (from, until) = played(
            self.decoded,
            frames - left_out,
            self.play_from,
            self.play_until,
        );
        let gain = self.gain;
        self.ready.extend(
            samples[(left_out + from) * self.channels..(left_out + until) * self.channels]
                .iter()
                .map(|sample| sample * gain),
        );
        self.decoded += (frames - left_out) as u64;
    }

    /// Readies silence in the place of frames that could not be decoded.
    fn stand_in(&mut self, frames: usize) {
        let (from, until) = played(self.decoded, frames, self.play_from, self.play_until);
        self.ready
            .resize(self.ready.len() + (until - from) * self.channels, 0.0);
        self.decoded += frames as u64;
    }
}

/// Which of `frames` frames, the first of them being frame `at` of the
/// stream, are among those played: from which to before which.
fn played(at: u64, frames: usize, play_from: u64, play_until: u64) -> (usize, usize) {
    let from = play_from.saturating_sub(at).min(frames as u64) as usize;
    let until = play_until.saturating_sub(at).min(frames as u64) as usize;
    (from, until.max(from))
}

fn tags_only() -> Error {
    Error::Invalid("the file was opened for its tags only".into())
}
