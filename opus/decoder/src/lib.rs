//! Opus audio for the Softaux Opus decoder plugin.
//!
//! The decoding of a packet is the `opuscule` crate's. What is here is what
//! the player needs around it. So far that is [`PacketDecoder`], which
//! decodes the packets of a stream with any number of channels.
//!
//! Design: "Opus Decoder Design" in Nornheim Architect.

mod packets;

pub use packets::{Layout, MOST_FRAMES, PacketDecoder, PacketError, SAMPLE_RATE};
