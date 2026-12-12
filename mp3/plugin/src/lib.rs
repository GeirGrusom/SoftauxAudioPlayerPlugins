//! The MP3 decoder plugin for the Softaux Audio Player.
//!
//! What an MP3 file is and holds is in the `softaux-mp3` crate, and the
//! decoding in `nanomp3` behind it. This crate is the decoder contract of
//! `softaux:plugin` over them: the host's input stream as what the library
//! reads from, and the library's format, tags, pictures and samples as what
//! the contract asks for.

mod stream;

use std::cell::RefCell;

use bindings::exports::softaux::plugin::decoder::{
    Guest, OpenConfig, Picture, PictureKind, ProbeMatch, SourceHint, SourceInfo, Tag,
};
use bindings::softaux::plugin::io::InputStream;
use bindings::softaux::plugin::types::{ParamValue, PluginError};
use softaux_mp3::{Error, Mp3, Probe, probe};

use stream::{Borrowed, Owned};

/// The most samples one call decodes. A call may give fewer than it was
/// asked for, and this keeps what is held between the two layouts small.
const MOST_AT_ONCE: usize = 4096;

/// An open file.
struct Source {
    file: Mp3<Owned>,
    channels: usize,
    /// What the library decoded last: one value for each channel in turn.
    /// The contract wants a channel whole, then the next.
    in_turn: Vec<f32>,
}

thread_local! {
    static SOURCE: RefCell<Option<Source>> = const { RefCell::new(None) };
}

fn plugin_error(error: Error) -> PluginError {
    match error {
        Error::Unsupported(reason) => PluginError::Unsupported(reason),
        Error::Invalid(reason) => PluginError::BadData(reason),
        Error::Io(error) => PluginError::Failed(format!("reading the file failed: {error}")),
    }
}

fn not_open() -> PluginError {
    PluginError::Failed("no file is open".into())
}

/// The kind of a picture, from the type ID3v2 numbers it with.
fn picture_kind(picture_type: u8) -> PictureKind {
    match picture_type {
        3 => PictureKind::FrontCover,
        4 => PictureKind::BackCover,
        7 | 8 => PictureKind::Artist,
        _ => PictureKind::Other,
    }
}

struct Plugin;

impl Guest for Plugin {
    fn probe(input: &InputStream, _hint: SourceHint) -> ProbeMatch {
        match probe(&mut Borrowed::new(input)) {
            Ok(Probe::Certain) => ProbeMatch::Certain,
            Ok(Probe::Possible) => ProbeMatch::Possible,
            Ok(Probe::No) | Err(_) => ProbeMatch::No,
        }
    }

    fn open(
        input: InputStream,
        _hint: SourceHint,
        config: OpenConfig,
        _params: Vec<ParamValue>,
    ) -> Result<SourceInfo, PluginError> {
        // For the tags alone, the tags at both ends and the start of the
        // audio are read, and no more.
        let file = Mp3::open(Owned::new(input), config.metadata_only).map_err(plugin_error)?;
        let info = file.info();
        SOURCE.set(Some(Source {
            file,
            channels: info.channels as usize,
            in_turn: Vec::new(),
        }));
        Ok(SourceInfo {
            sample_rate: info.sample_rate,
            channels: info.channels,
            frames: info.samples,
            seekable: true,
            subsongs: 1,
            format_name: "MP3".into(),
            // MP3 has no bit depth.
            bits_per_sample: None,
            bit_rate: Some(info.bit_rate),
            lossless: false,
        })
    }

    fn metadata() -> Vec<Tag> {
        SOURCE.with_borrow(|source| {
            source
                .iter()
                .flat_map(|source| source.file.tags())
                .map(|tag| Tag {
                    key: tag.key.clone(),
                    value: tag.value.clone(),
                })
                .collect()
        })
    }

    fn pictures() -> Vec<Picture> {
        SOURCE.with_borrow(|source| {
            source
                .iter()
                .flat_map(|source| source.file.pictures())
                .map(|picture| Picture {
                    kind: picture_kind(picture.picture_type),
                    media_type: picture.media_type.clone(),
                    data: picture.data.clone(),
                })
                .collect()
        })
    }

    fn decode(max_frames: u32) -> Result<Vec<f32>, PluginError> {
        SOURCE.with_borrow_mut(|source| {
            let source = source.as_mut().ok_or_else(not_open)?;
            let channels = source.channels;
            let wanted = (max_frames as usize).min(MOST_AT_ONCE);
            source.in_turn.resize(wanted * channels, 0.0);
            let values = source
                .file
                .read(&mut source.in_turn)
                .map_err(plugin_error)?;
            let decoded = &source.in_turn[..values];
            let mut samples = Vec::with_capacity(values);
            for channel in 0..channels {
                samples.extend(decoded.iter().skip(channel).step_by(channels));
            }
            Ok(samples)
        })
    }

    fn seek(frame: u64) -> Result<u64, PluginError> {
        SOURCE.with_borrow_mut(|source| {
            let source = source.as_mut().ok_or_else(not_open)?;
            source.file.seek(frame).map_err(plugin_error)
        })
    }

    fn set_param(_param: u32, _value: ParamValue) {}
}

/// The bindings `wit-bindgen` generates for this plugin's world.
mod bindings {
    #![allow(
        unsafe_code,
        clippy::undocumented_unsafe_blocks,
        clippy::missing_safety_doc,
        reason = "generated code that crosses the component boundary, where values are passed as raw pointers and lengths"
    )]

    wit_bindgen::generate!({
    path: "../../wit",
    world: "decoder-plugin",
    });

    use super::Plugin;

    export!(Plugin);
}
