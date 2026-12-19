//! Finding the pages of a file.

use std::io::{ErrorKind, Read, Seek, SeekFrom};

use crate::Error;
use crate::crc;

/// What every page begins with.
const CAPTURE: &[u8; 4] = b"OggS";

/// The length of a page's header before its table of segment lengths.
const HEADER: usize = 27;

/// How much is asked of the source at a time.
const READ_CHUNK: usize = 64 * 1024;

/// How many times something that begins like a page may have a wrong
/// checksum before the rest of the file is given up. Each costs a checksum
/// over up to 65 kB, and a file made to have one every few bytes would
/// otherwise cost that for each.
pub const MOST_BAD_PAGES: usize = 1000;

/// One page of the file. It borrows from the reader, and is gone when the
/// next page is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page<'a> {
    /// Where in the file the page begins.
    pub offset: u64,
    /// True when the page begins with the rest of a packet that an earlier
    /// page began.
    pub continued: bool,
    /// True for the first page of its stream.
    pub first: bool,
    /// True for the last page of its stream.
    pub last: bool,
    /// The position in time of the end of the last packet that ends in the
    /// page, in the unit of whatever the stream holds. `None` when no
    /// packet ends in the page.
    pub granule: Option<u64>,
    /// The number of the stream the page belongs to.
    pub serial: u32,
    /// The page's number in its stream.
    pub sequence: u32,
    /// The lengths of the page's segments. A packet is a run of segments
    /// of 255 bytes ended by a shorter one.
    pub lacing: &'a [u8],
    /// The segments, one after another.
    pub body: &'a [u8],
}

/// Reads a file page by page.
pub struct Pages<R> {
    source: R,
    /// A piece of the file. The bytes from `start` on are yet to be looked
    /// at.
    buffer: Vec<u8>,
    start: usize,
    /// Where in the file the buffer begins.
    buffer_offset: u64,
    /// True once the source has reported its end.
    ended: bool,
    bad_pages: usize,
}

impl<R: Read> Pages<R> {
    /// Reads from where the source is. Nothing is read until a page is
    /// asked for.
    pub fn new(source: R) -> Self {
        Self {
            source,
            buffer: Vec::new(),
            start: 0,
            buffer_offset: 0,
            ended: false,
            bad_pages: 0,
        }
    }

    /// The next whole page with a right checksum, of whatever stream.
    /// What lies before it and is not such a page is passed over. `None`
    /// at the end of the file.
    pub fn next_page(&mut self) -> Result<Option<Page<'_>>, Error> {
        let (begin, segments, length) = loop {
            if self.bad_pages >= MOST_BAD_PAGES {
                return Err(Error::TooDamaged {
                    offset: self.offset(),
                });
            }
            if !self.fill(HEADER)? {
                return Ok(None);
            }
            let window = &self.buffer[self.start..];
            if !window.starts_with(CAPTURE) {
                // On to the next place a page could begin at, keeping the
                // last bytes: they may be the start of the four.
                let skip = window[1..]
                    .windows(CAPTURE.len())
                    .position(|bytes| bytes == CAPTURE)
                    .map_or(window.len() - (CAPTURE.len() - 1), |found| found + 1);
                self.start += skip;
                continue;
            }
            // The only version of the format there is.
            if window[4] != 0 {
                self.start += 1;
                continue;
            }
            let segments = usize::from(window[26]);
            if !self.fill(HEADER + segments)? {
                self.start += 1;
                continue;
            }
            let window = &self.buffer[self.start..];
            let body: usize = window[HEADER..HEADER + segments]
                .iter()
                .map(|&length| usize::from(length))
                .sum();
            let length = HEADER + segments + body;
            if !self.fill(length)? {
                self.start += 1;
                continue;
            }
            let page = &self.buffer[self.start..self.start + length];
            // The checksum is over the page with zeroes where it stands.
            let stated = u32::from_le_bytes([page[22], page[23], page[24], page[25]]);
            let found = crc::update(
                crc::update(crc::update(0, &page[..22]), &[0; 4]),
                &page[26..],
            );
            if found != stated {
                self.bad_pages += 1;
                self.start += 1;
                continue;
            }
            let begin = self.start;
            self.start += length;
            break (begin, segments, length);
        };

        let page = &self.buffer[begin..begin + length];
        let flags = page[5];
        let granule = u64::from_le_bytes([
            page[6], page[7], page[8], page[9], page[10], page[11], page[12], page[13],
        ]);
        Ok(Some(Page {
            offset: self.buffer_offset + begin as u64,
            continued: flags & 0x01 != 0,
            first: flags & 0x02 != 0,
            last: flags & 0x04 != 0,
            granule: (granule != u64::MAX).then_some(granule),
            serial: u32::from_le_bytes([page[14], page[15], page[16], page[17]]),
            sequence: u32::from_le_bytes([page[18], page[19], page[20], page[21]]),
            lacing: &page[HEADER..HEADER + segments],
            body: &page[HEADER + segments..],
        }))
    }

    /// Where in the file the next byte to look at is: after the page given
    /// last.
    pub fn offset(&self) -> u64 {
        self.buffer_offset + self.start as u64
    }

    /// Reads until the buffer holds `wanted` bytes from `start` on. False
    /// when the file ends before that.
    fn fill(&mut self, wanted: usize) -> Result<bool, Error> {
        while self.buffer.len() - self.start < wanted {
            if self.ended {
                return Ok(false);
            }
            // What has been looked at is dropped before more is read, so
            // the buffer stays at a page or two.
            if self.start > 0 {
                self.buffer.drain(..self.start);
                self.buffer_offset += self.start as u64;
                self.start = 0;
            }
            let held = self.buffer.len();
            self.buffer.resize(held + READ_CHUNK, 0);
            let read = loop {
                match self.source.read(&mut self.buffer[held..]) {
                    Ok(read) => break read,
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(error) => {
                        self.buffer.truncate(held);
                        return Err(error.into());
                    }
                }
            };
            self.buffer.truncate(held + read);
            self.ended = read == 0;
        }
        Ok(true)
    }
}

impl<R: Read + Seek> Pages<R> {
    /// Goes on from another place in the file, which need not be where a
    /// page begins: the next page is the first whole one from there. The
    /// count of damaged pages starts again, since from a place inside a
    /// page some of what follows looks like one and is not.
    pub fn jump(&mut self, offset: u64) -> Result<(), Error> {
        self.source.seek(SeekFrom::Start(offset))?;
        self.buffer.clear();
        self.start = 0;
        self.buffer_offset = offset;
        self.ended = false;
        self.bad_pages = 0;
        Ok(())
    }
}
