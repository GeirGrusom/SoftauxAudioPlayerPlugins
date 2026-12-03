//! The tempo and pitch plugin for the Softaux Audio Player.
//!
//! The work is in the `softaux-tempo-vocoder` crate. This crate is the DSP
//! contract of `softaux:plugin` over it: an effect like any other, which
//! gives back more or fewer frames than it reads.
//!
//! A DSP plugin must not allocate from a general-purpose allocator while it
//! processes. The plugin's allocator is the block arena of
//! `softaux-dsp-support`, reserved in `prepare`: the block and the parameter
//! changes the host places in the plugin's memory for a call come from it,
//! and so does the block returned. Everything the vocoder needs is allocated
//! in `prepare`, before the arena is reserved.
//!
//! An instance is prepared once: the host makes a new instance for a new
//! output format.

use std::cell::RefCell;

use bindings::exports::softaux::plugin::dsp::{Guest, Processed, StreamConfig, StreamInfo};
use bindings::softaux::plugin::types::{ParamChange, ParamValue, PluginError};
use softaux_tempo_vocoder::{Rate, Stretcher};

/// The parameters, in manifest order: how fast the audio plays, 1 being as
/// it was recorded, and how many semitones its pitch is raised by.
const PARAM_TEMPO: u32 = 0;
const PARAM_PITCH: u32 = 1;

/// Parameter changes a block the arena is sized for. The Rust bindings copy
/// the list, so each change is held twice.
const MAX_CHANGES_PER_BLOCK: usize = 64;
const CHANGE_BYTES: usize = 16;
const ARENA_MARGIN: usize = 1024;

struct State {
    stretcher: Stretcher,
    rate: Rate,
    channels: usize,
    /// The most frames a call may return.
    room: usize,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn number(value: &ParamValue) -> Option<f64> {
    match value {
        ParamValue::Number(number) => Some(f64::from(*number)),
        _ => None,
    }
}

/// What a pitch raised by this many semitones multiplies frequencies by.
fn pitch_of(semitones: f64) -> f64 {
    2f64.powf(semitones / 12.0)
}

/// Sets the parameter of this index, when it is one the plugin has and the
/// value is a number.
fn set(rate: &mut Rate, param: u32, value: &ParamValue) {
    let Some(number) = number(value) else {
        return;
    };
    match param {
        PARAM_TEMPO => rate.tempo = number,
        PARAM_PITCH => rate.pitch = pitch_of(number),
        _ => {}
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
        let mut rate = Rate::UNCHANGED;
        for (index, value) in params.iter().enumerate() {
            if number(value).is_none() {
                return Err(PluginError::Failed(format!(
                    "parameter {index} must be a number"
                )));
            }
            set(&mut rate, index as u32, value);
        }
        let channels = config.channels as usize;
        let stretcher = Stretcher::new(config.sample_rate, channels);
        let info = StreamInfo {
            latency_frames: stretcher.latency_frames() as u32,
            tail_frames: stretcher.tail_frames() as u32,
        };
        STATE.set(Some(State {
            stretcher,
            rate,
            channels,
            room: config.max_output_frames as usize,
        }));

        // From here on requests are served by the arena: the block the host
        // writes, and the block returned, which is made beside it with room
        // for the most there can be. The bindings hand back a block that is
        // exactly as long as what it holds, so one that is not full is
        // copied to a third place.
        let frame_bytes = channels * size_of::<f32>();
        softaux_dsp_support::reserve_block_arena(
            (config.max_block_frames as usize + 2 * config.max_output_frames as usize)
                * frame_bytes
                + 2 * MAX_CHANGES_PER_BLOCK * CHANGE_BYTES
                + ARENA_MARGIN,
        );
        Ok(info)
    }

    fn process(samples: Vec<f32>, changes: Vec<ParamChange>) -> Processed {
        STATE.with_borrow_mut(|state| {
            let Some(state) = state else {
                return Processed {
                    samples: Vec::new(),
                    frames_read: 0,
                };
            };
            // A change holds from the block it comes with: where in the
            // output a frame of the block comes out is not known until the
            // block is done.
            for change in &changes {
                set(&mut state.rate, change.param, &change.value);
            }
            // From the arena, like the block itself.
            let mut made = Vec::with_capacity(state.room * state.channels);
            let read = state
                .stretcher
                .process(&samples, state.rate, state.room, &mut made);
            Processed {
                samples: made,
                frames_read: read as u32,
            }
        })
    }

    fn reset() {
        STATE.with_borrow_mut(|state| {
            if let Some(state) = state {
                state.stretcher.reset();
            }
        });
    }

    /// The plugin has no state beyond its parameters, which the player
    /// keeps.
    fn save_state() -> Vec<u8> {
        Vec::new()
    }

    fn load_state(state: Vec<u8>) -> Result<(), PluginError> {
        if state.is_empty() {
            Ok(())
        } else {
            Err(PluginError::BadState(
                "the plugin saves no state, and this is not nothing".into(),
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
