//! The plugin packages, built and packed, for the tests in `tests/` to load
//! through the player's Plugin Host.
//!
//! The build script builds each plugin for WebAssembly and packs it as
//! `tools/pack` does, so the tests run against what a release would hold.

/// The FLAC decoder's plugin package.
pub const FLAC_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/flac-decoder.softaux-plugin"));

/// The DSD decoder's plugin package.
pub const DSD_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/dsd-decoder.softaux-plugin"));

/// The MP3 decoder's plugin package.
pub const MP3_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/mp3-decoder.softaux-plugin"));

/// The Opus decoder's plugin package.
pub const OPUS_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/opus-decoder.softaux-plugin"));

/// The WAV decoder's plugin package.
pub const WAV_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/wav-decoder.softaux-plugin"));

/// The equalizer's plugin package.
pub const EQUALIZER_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/equalizer.softaux-plugin"));

/// The spectrum analyser's plugin package.
pub const SPECTRUM_PACKAGE: &[u8] = include_bytes!(concat!(
    env!("OUT_DIR"),
    "/spectrum-analyser.softaux-plugin"
));

/// The tempo and pitch plugin's package.
pub const TEMPO_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/tempo-and-pitch.softaux-plugin"));

/// The scene visualizer's plugin package.
pub const SCENES_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/scenes.softaux-plugin"));
