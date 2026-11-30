//! The FLAC decoder plugin for the Softaux Audio Player.
//!
//! The decoding is in the `softaux-flac` crate. This crate is the decoder
//! contract of `softaux:plugin` over it: the host's input stream as what the
//! library reads from, and the library's stream information, tags, pictures
//! and samples as what the contract asks for.

mod stream;

use std::cell::RefCell;

use bindings::exports::softaux::plugin::decoder::{
    Guest, OpenConfig, Picture, PictureKind, ProbeMatch, SourceHint, SourceInfo, Tag,
};
use bindings::softaux::plugin::host::{LogLevel, log};
use bindings::softaux::plugin::io::InputStream;
use bindings::softaux::plugin::types::{ParamValue, PluginError};
use softaux_flac::{Error, Reader, is_flac};

use stream::{Borrowed, Owned};

/// An open file.
struct Source {
    reader: Reader<Owned>,
    /// The samples of the block being handed out, as floats, channel after
    /// channel.
    block: Vec<f32>,
    /// How many frames `block` holds, and how many of them have been handed
    /// out.
    block_frames: usize,
    handed_out: usize,
    /// What an integer sample is multiplied by to be a float within one.
    scale: f32,
}

thread_local! {
    static SOURCE: RefCell<Option<Source>> = const { RefCell::new(None) };
}

fn plugin_error(error: Error) -> PluginError {
    match error {
        Error::NotFlac => PluginError::Unsupported("not a FLAC file".into()),
        Error::Invalid(reason) => PluginError::BadData(reason),
        Error::Io(error) => PluginError::Failed(format!("reading the file failed: {error}")),
    }
}

fn not_open() -> PluginError {
    PluginError::Failed("no file is open".into())
}

/// The kind of a picture, from the type FLAC numbers it with.
fn picture_kind(picture_type: u32) -> PictureKind {
    match picture_type {
        3 => PictureKind::FrontCover,
        4 => PictureKind::BackCover,
        7 | 8 => PictureKind::Artist,
        _ => PictureKind::Other,
    }
}

impl Source {
    /// Decodes the next block into `block`. False at the end of the audio.
    fn fill(&mut self) -> Result<bool, PluginError> {
        let decoded = self.reader.next_block();
        let frames = match decoded {
            Ok(Some(block)) => {
                self.block.clear();
                for channel in 0..block.channels() {
                    self.block.extend(
                        block
                            .channel(channel)
                            .iter()
                            .map(|&sample| sample as f32 * self.scale),
                    );
                }
                block.len()
            }
            Ok(None) => return Ok(false),
            Err(error) => return Err(plugin_error(error)),
        };
        self.block_frames = frames;
        self.handed_out = 0;
        // One warning for each stretch of the file that could not be played.
        for damage in self.reader.take_damage() {
            log(
                LogLevel::Warning,
                &format!(
                    "{} samples from sample {} are played as silence: {}",
                    damage.samples, damage.sample, damage.reason
                ),
            );
        }
        Ok(true)
    }
}

struct Plugin;

impl Guest for Plugin {
    fn probe(input: &InputStream, _hint: SourceHint) -> ProbeMatch {
        match is_flac(&mut Borrowed::new(input)) {
            Ok(true) => ProbeMatch::Certain,
            _ => ProbeMatch::No,
        }
    }

    fn open(
        input: InputStream,
        _hint: SourceHint,
        _config: OpenConfig,
        _params: Vec<ParamValue>,
    ) -> Result<SourceInfo, PluginError> {
        // The metadata is read here and no audio: an open for tags alone
        // costs nothing more than this.
        let reader = Reader::open(Owned::new(input)).map_err(plugin_error)?;
        let metadata = reader.metadata();
        let stream = &metadata.stream_info;
        let audio_bits = (metadata.size - metadata.first_frame) * 8;
        let bit_rate = stream.total_samples.map(|samples| {
            let rate =
                u128::from(audio_bits) * u128::from(stream.sample_rate) / u128::from(samples);
            u32::try_from(rate).unwrap_or(u32::MAX)
        });
        let info = SourceInfo {
            sample_rate: stream.sample_rate,
            channels: stream.channels,
            frames: stream.total_samples,
            seekable: true,
            subsongs: 1,
            format_name: "FLAC".into(),
            bits_per_sample: Some(stream.bits_per_sample),
            bit_rate,
            lossless: true,
        };
        // Up to 24 bits every sample has a float of its own; above that the
        // nearest one is used.
        let scale = 1.0 / (1u64 << (stream.bits_per_sample - 1)) as f32;
        SOURCE.set(Some(Source {
            reader,
            block: Vec::new(),
            block_frames: 0,
            handed_out: 0,
            scale,
        }));
        Ok(info)
    }

    fn metadata() -> Vec<Tag> {
        SOURCE.with_borrow(|source| {
            source
                .iter()
                .flat_map(|source| source.reader.metadata().tags())
                .map(|tag| Tag {
                    key: tag.key,
                    value: tag.value,
                })
                .collect()
        })
    }

    fn pictures() -> Vec<Picture> {
        SOURCE.with_borrow(|source| {
            source
                .iter()
                .flat_map(|source| &source.reader.metadata().pictures)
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
            if source.handed_out == source.block_frames && !source.fill()? {
                return Ok(Vec::new());
            }
            // A call gives what is left of one block, or as much of it as
            // was asked for.
            let frames = (source.block_frames - source.handed_out).min(max_frames as usize);
            let channels = source
                .block
                .len()
                .checked_div(source.block_frames)
                .unwrap_or(0);
            let mut samples = Vec::with_capacity(frames * channels);
            for channel in source.block.chunks_exact(source.block_frames.max(1)) {
                samples.extend_from_slice(&channel[source.handed_out..][..frames]);
            }
            source.handed_out += frames;
            Ok(samples)
        })
    }

    fn seek(frame: u64) -> Result<u64, PluginError> {
        SOURCE.with_borrow_mut(|source| {
            let source = source.as_mut().ok_or_else(not_open)?;
            source.block_frames = 0;
            source.handed_out = 0;
            source.reader.seek(frame).map_err(plugin_error)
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
