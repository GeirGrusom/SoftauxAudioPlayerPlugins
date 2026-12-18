//! Ogg pages written for the tests, from the format's description and not
//! with the crate's own code.

#![allow(
    dead_code,
    reason = "each test file uses its own part of what is shared here"
)]

use softaux_ogg::{Error, Event, Packets};

/// The page's checksum, bit by bit.
fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in bytes {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// A piece of a packet as a page holds it.
#[derive(Clone, Copy)]
pub enum Piece<'a> {
    /// The packet ends in this page: its whole, or its last part.
    End(&'a [u8]),
    /// The packet goes on in the next page. Its length must be a multiple
    /// of 255, which is what the format can say.
    Open(&'a [u8]),
}

/// A page to write.
#[derive(Clone)]
pub struct PageSpec<'a> {
    pub serial: u32,
    pub sequence: u32,
    pub granule: u64,
    pub continued: bool,
    pub first: bool,
    pub last: bool,
    pub pieces: Vec<Piece<'a>>,
}

/// The granule position of a page in which no packet ends.
pub const NO_GRANULE: u64 = u64::MAX;

impl<'a> PageSpec<'a> {
    pub fn new(serial: u32, sequence: u32, pieces: &[Piece<'a>]) -> Self {
        Self {
            serial,
            sequence,
            granule: 0,
            continued: false,
            first: false,
            last: false,
            pieces: pieces.to_vec(),
        }
    }

    pub fn granule(mut self, granule: u64) -> Self {
        self.granule = granule;
        self
    }

    pub fn continued(mut self) -> Self {
        self.continued = true;
        self
    }

    pub fn last(mut self) -> Self {
        self.last = true;
        self
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut lacing = Vec::new();
        let mut body = Vec::new();
        for piece in &self.pieces {
            let (data, ends) = match piece {
                Piece::End(data) => (data, true),
                Piece::Open(data) => (data, false),
            };
            lacing.extend(std::iter::repeat_n(255u8, data.len() / 255));
            if ends {
                lacing.push((data.len() % 255) as u8);
            } else {
                assert_eq!(data.len() % 255, 0, "an open piece is whole segments");
            }
            body.extend_from_slice(data);
        }
        let flags = u8::from(self.continued) | u8::from(self.first) << 1 | u8::from(self.last) << 2;
        let mut page = b"OggS\0".to_vec();
        page.push(flags);
        page.extend_from_slice(&self.granule.to_le_bytes());
        page.extend_from_slice(&self.serial.to_le_bytes());
        page.extend_from_slice(&self.sequence.to_le_bytes());
        page.extend_from_slice(&[0; 4]);
        page.push(u8::try_from(lacing.len()).expect("at most 255 segments in a page"));
        page.extend_from_slice(&lacing);
        page.extend_from_slice(&body);
        let crc = checksum(&page);
        page[22..26].copy_from_slice(&crc.to_le_bytes());
        page
    }
}

/// Bytes that can be told apart: `length` of them, counting up from `seed`.
pub fn pattern(seed: u8, length: usize) -> Vec<u8> {
    (0..length)
        .map(|index| seed.wrapping_add(index as u8))
        .collect()
}

/// Everything reading the file gives, to its end.
pub fn events(file: &[u8]) -> Vec<Event> {
    events_of(Packets::new(file)).expect("the file is read to its end")
}

pub fn events_of(mut packets: Packets<&[u8]>) -> Result<Vec<Event>, Error> {
    let mut events = Vec::new();
    while let Some(event) = packets.next_event()? {
        events.push(event);
    }
    Ok(events)
}

/// The data of the packets among the events.
pub fn packets(events: &[Event]) -> Vec<&[u8]> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Packet(packet) => Some(packet.data.as_slice()),
            _ => None,
        })
        .collect()
}
