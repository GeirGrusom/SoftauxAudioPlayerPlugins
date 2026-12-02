//! The plugin packages, built and packed, for the tests in `tests/` to load
//! through the player's Plugin Host.
//!
//! The build script builds each plugin for WebAssembly and packs it as
//! `tools/pack` does, so the tests run against what a release would hold.

/// The FLAC decoder's plugin package.
pub const FLAC_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/flac-decoder.softaux-plugin"));

/// The equalizer's plugin package.
pub const EQUALIZER_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/equalizer.softaux-plugin"));

/// The spectrum analyser's plugin package.
pub const SPECTRUM_PACKAGE: &[u8] = include_bytes!(concat!(
    env!("OUT_DIR"),
    "/spectrum-analyser.softaux-plugin"
));

/// The time stretcher's plugin package.
pub const STRETCHER_PACKAGE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/time-stretcher.softaux-plugin"));
