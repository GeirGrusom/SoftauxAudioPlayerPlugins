//! The graphic equalizer DSP plugin for the Softaux Audio Player.
//!
//! The filtering is in the `softaux-equalizer-filters` crate. This crate is
//! the DSP contract of `softaux:plugin` over it.
//!
//! A DSP plugin must not allocate from a general-purpose allocator while it
//! processes. The plugin's allocator is the block arena of
//! `softaux-dsp-support`, reserved in `prepare`: the block and the parameter
//! changes the host places in the plugin's memory for a call come from it,
//! and the block is filtered where it lies and handed back. Everything else
//! the plugin needs is allocated in `prepare`, before the arena is reserved.
//!
//! An instance is prepared once: the host makes a new instance for a new
//! output format.

use std::cell::RefCell;

use bindings::exports::softaux::plugin::dsp::{Guest, Processed, StreamConfig, StreamInfo};
use bindings::softaux::plugin::types::{ParamChange, ParamValue, PluginError};
use softaux_equalizer_filters::{BANDS, Equalizer, Settings, TAIL_SECONDS};

/// The index of the pre-amplifier among the parameters, in manifest order.
/// The bands follow it, from the lowest up.
const PARAM_PREAMP: u32 = 0;

/// Parameter changes a block the arena is sized for. The Rust bindings copy
/// the list, so each change is held twice.
const MAX_CHANGES_PER_BLOCK: usize = 64;
const CHANGE_BYTES: usize = 16;
const ARENA_MARGIN: usize = 1024;

thread_local! {
    static EQUALIZER: RefCell<Option<Equalizer>> = const { RefCell::new(None) };
}

fn decibels(value: &ParamValue) -> Option<f32> {
    match value {
        ParamValue::Number(decibels) => Some(*decibels),
        _ => None,
    }
}

/// Sets the parameter of this index, when it is one the equalizer has and
/// the value is a number.
fn set(equalizer: &mut Equalizer, param: u32, value: &ParamValue) {
    let Some(decibels) = decibels(value) else {
        return;
    };
    if param == PARAM_PREAMP {
        equalizer.set_preamp(decibels);
    } else {
        equalizer.set_band(param as usize - 1, decibels);
    }
}

struct Plugin;

impl Guest for Plugin {
    fn prepare(config: StreamConfig, params: Vec<ParamValue>) -> Result<StreamInfo, PluginError> {
        if config.channels == 0 {
            return Err(PluginError::Unsupported("no channels".into()));
        }
        if config.sample_rate == 0 {
            return Err(PluginError::Unsupported("a sample rate of 0".into()));
        }
        // The settings hold from the first sample: they are not approached.
        let mut settings = Settings::default();
        for (index, value) in params.iter().enumerate() {
            let decibels = decibels(value).ok_or_else(|| {
                PluginError::Failed(format!("parameter {index} must be a number"))
            })?;
            match index {
                0 => settings.preamp = decibels,
                band if band <= BANDS => settings.bands[band - 1] = decibels,
                _ => {}
            }
        }
        EQUALIZER.set(Some(Equalizer::new(
            config.sample_rate,
            config.channels as usize,
            &settings,
        )));

        // From here on requests are served by the arena.
        let block_bytes =
            config.max_block_frames as usize * config.channels as usize * size_of::<f32>();
        softaux_dsp_support::reserve_block_arena(
            block_bytes + 2 * MAX_CHANGES_PER_BLOCK * CHANGE_BYTES + ARENA_MARGIN,
        );

        Ok(StreamInfo {
            latency_frames: 0,
            tail_frames: (TAIL_SECONDS * f64::from(config.sample_rate)).ceil() as u32,
        })
    }

    fn process(mut samples: Vec<f32>, mut changes: Vec<ParamChange>) -> Processed {
        let mut frames_read = 0;
        EQUALIZER.with_borrow_mut(|equalizer| {
            let Some(equalizer) = equalizer else { return };
            let channels = equalizer.channels();
            if !samples.len().is_multiple_of(channels) {
                return;
            }
            let frames = samples.len() / channels;
            frames_read = frames as u32;
            // Each change holds from its frame: the block is filtered up to
            // there with the settings before it. Sorting in place needs no
            // memory.
            changes.sort_unstable_by_key(|change| change.offset);
            let mut done = 0;
            for change in &changes {
                let from = (change.offset as usize).min(frames);
                equalizer.process(&mut samples, frames, done..from);
                set(equalizer, change.param, &change.value);
                done = from;
            }
            equalizer.process(&mut samples, frames, done..frames);
        });
        // The block the host wrote into the arena is returned in place: as
        // many frames as were given, all of them read.
        Processed {
            samples,
            frames_read,
        }
    }

    fn reset() {
        EQUALIZER.with_borrow_mut(|equalizer| {
            if let Some(equalizer) = equalizer {
                equalizer.reset();
            }
        });
    }

    /// The equalizer has no state beyond its parameters, which the player
    /// keeps.
    fn save_state() -> Vec<u8> {
        Vec::new()
    }

    fn load_state(state: Vec<u8>) -> Result<(), PluginError> {
        if state.is_empty() {
            Ok(())
        } else {
            Err(PluginError::BadState(
                "the equalizer saves no state, and this is not nothing".into(),
            ))
        }
    }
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
    world: "dsp-plugin",
    });

    use super::Plugin;

    export!(Plugin);
}
