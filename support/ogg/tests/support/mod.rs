//! What the tests share.

#![allow(
    dead_code,
    unused_imports,
    reason = "each test file uses its own part of what is shared here"
)]

use softaux_ogg::{Error, Event, Packets};
pub use softaux_ogg_testing::{NO_GRANULE, PageSpec, Piece, pattern};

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
