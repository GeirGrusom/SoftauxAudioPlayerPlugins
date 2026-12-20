//! The packets of one stream, put together from its pages.

use std::collections::VecDeque;
use std::io::{Read, Seek};

use crate::Error;
use crate::pages::{Page, Pages};

/// The largest packet put together unless another limit is set. Larger
/// ones are left out, so that a file cannot ask for any amount of memory.
/// The largest packets of real files are tags with pictures in them.
pub const MOST_PACKET_BYTES: usize = 32 * 1024 * 1024;

/// One packet of the stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    /// What the packet holds.
    pub data: Vec<u8>,
    /// The position in time of the packet's end, in the unit of whatever
    /// the stream holds. Only the last packet that ends in a page has one:
    /// it is the page's.
    pub granule: Option<u64>,
    /// True for the last packet of the stream's last page.
    pub last: bool,
    /// Where in the file the page begins that the packet ends in.
    pub page_offset: u64,
}

/// A place where the stream's pages do not follow each other: pages are
/// missing, or were left out for their checksum. A packet that was begun
/// before it and not ended is not given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// Where in the file the page after the gap begins.
    pub offset: u64,
    /// The number the page there should have had.
    pub expected: u32,
    /// The number it has.
    pub found: u32,
}

/// A packet that was left out for its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLarge {
    /// Where in the file the page begins in which it passed the limit.
    pub offset: u64,
    /// The limit, in bytes.
    pub limit: usize,
}

/// What reading a stream gives, in the order of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Packet(Packet),
    Gap(Gap),
    TooLarge(TooLarge),
}

/// Reads the packets of the stream a file begins with. Pages of other
/// streams are passed over, and reading ends with the stream's last page,
/// so of a file of several streams one after another the first is read.
pub struct Packets<R> {
    pages: Pages<R>,
    assembly: Assembly,
}

impl<R: Read> Packets<R> {
    /// Reads from where the source is. Nothing is read until an event is
    /// asked for.
    pub fn new(source: R) -> Self {
        Self {
            pages: Pages::new(source),
            assembly: Assembly {
                limit: MOST_PACKET_BYTES,
                serial: None,
                expected: None,
                partial: Vec::new(),
                begun: false,
                skipping: false,
                ended: false,
                events: VecDeque::new(),
            },
        }
    }

    /// Sets the size above which a packet is left out.
    #[must_use]
    pub fn with_packet_limit(mut self, bytes: usize) -> Self {
        self.assembly.limit = bytes;
        self
    }

    /// The number of the stream that is read: that of the file's first
    /// page. `None` until a page has been read.
    pub fn serial(&self) -> Option<u32> {
        self.assembly.serial
    }

    /// The next packet, or what stands in the place of one. `None` at the
    /// end of the stream or of the file.
    pub fn next_event(&mut self) -> Result<Option<Event>, Error> {
        loop {
            if let Some(event) = self.assembly.events.pop_front() {
                return Ok(Some(event));
            }
            if self.assembly.ended {
                return Ok(None);
            }
            match self.pages.next_page()? {
                Some(page) => self.assembly.take(&page),
                None => return Ok(None),
            }
        }
    }
}

impl<R: Read + Seek> Packets<R> {
    /// Goes on from another place in the file, which need not be where a
    /// page begins, with the same stream. The first packet given is the
    /// first that begins after that place; no gap is reported there.
    pub fn jump(&mut self, offset: u64) -> Result<(), Error> {
        self.pages.jump(offset)?;
        self.assembly.expected = None;
        self.assembly.drop_partial();
        self.assembly.skipping = false;
        self.assembly.ended = false;
        self.assembly.events.clear();
        Ok(())
    }

    /// The pages under the packets, of every stream, for looking around in
    /// the file. After reading pages here, [`Self::jump`] says where the
    /// packets go on from.
    pub fn pages(&mut self) -> &mut Pages<R> {
        &mut self.pages
    }
}

/// The state between pages.
struct Assembly {
    limit: usize,
    serial: Option<u32>,
    /// The number the stream's next page should have. `None` before the
    /// first page, and after a jump.
    expected: Option<u32>,
    /// The packet that is being put together.
    partial: Vec<u8>,
    /// True when `partial` is a packet that has begun and not ended.
    begun: bool,
    /// True while the rest of a packet is passed over: one whose start is
    /// missing, or one that is too large.
    skipping: bool,
    /// True once the stream's last page has been taken.
    ended: bool,
    events: VecDeque<Event>,
}

impl Assembly {
    fn take(&mut self, page: &Page<'_>) {
        match self.serial {
            None => self.serial = Some(page.serial),
            Some(serial) if serial != page.serial => return,
            Some(_) => {}
        }
        if let Some(expected) = self.expected
            && page.sequence != expected
        {
            self.events.push_back(Event::Gap(Gap {
                offset: page.offset,
                expected,
                found: page.sequence,
            }));
            self.drop_partial();
        }
        self.expected = Some(page.sequence.wrapping_add(1));

        if !page.continued {
            // Whatever was begun has no end.
            self.drop_partial();
            self.skipping = false;
        } else if !self.begun {
            // The rest of a packet whose start is not there.
            self.skipping = true;
        }

        let mut last_packet = None;
        let mut body = page.body;
        for &length in page.lacing {
            let (segment, rest) = body.split_at(usize::from(length));
            body = rest;
            if !self.skipping {
                if self.partial.len() + segment.len() > self.limit {
                    self.events.push_back(Event::TooLarge(TooLarge {
                        offset: page.offset,
                        limit: self.limit,
                    }));
                    self.drop_partial();
                    self.skipping = true;
                } else {
                    self.partial.extend_from_slice(segment);
                    self.begun = true;
                }
            }
            // A segment shorter than 255 bytes ends its packet.
            if length < 255 {
                if self.skipping {
                    self.skipping = false;
                } else {
                    last_packet = Some(self.events.len());
                    self.events.push_back(Event::Packet(Packet {
                        data: std::mem::take(&mut self.partial),
                        granule: None,
                        last: false,
                        page_offset: page.offset,
                    }));
                    self.begun = false;
                }
            }
        }

        if let Some(Event::Packet(packet)) = last_packet.and_then(|at| self.events.get_mut(at)) {
            packet.granule = page.granule;
            packet.last = page.last;
        }
        self.ended = page.last;
    }

    fn drop_partial(&mut self) {
        self.partial.clear();
        self.begun = false;
    }
}
