//! The time stretcher plugin for the Softaux Audio Player.
//!
//! The stretching is in the `softaux-stretch-vocoder` crate. This crate is
//! the stretcher contract of `softaux:plugin` over it.
//!
//! A stretcher is called where audio is decoded, not on the thread that
//! feeds the device, so it allocates as it needs to.
//!
//! The plugin has no parameters of its own: what the listener sets is the
//! tempo and the pitch, which come with every call.

use std::cell::RefCell;

use bindings::exports::softaux::plugin::stretcher::{Guest, Rate, StretchConfig, Stretched};
use bindings::softaux::plugin::types::{ParamValue, PluginError};
use softaux_stretch_vocoder::{self as vocoder, Stretcher};

thread_local! {
    static STRETCHER: RefCell<Option<Stretcher>> = const { RefCell::new(None) };
}

fn rate(from: Rate) -> vocoder::Rate {
    vocoder::Rate {
        tempo: f64::from(from.tempo),
        pitch: f64::from(from.pitch),
    }
}

fn stretched(from: vocoder::Stretched) -> Stretched {
    Stretched {
        samples: from.samples,
        position: from.position,
    }
}

fn not_prepared() -> PluginError {
    PluginError::Failed("not prepared".into())
}

struct Plugin;

impl Guest for Plugin {
    fn prepare(config: StretchConfig, _params: Vec<ParamValue>) -> Result<(), PluginError> {
        if config.channels == 0 {
            return Err(PluginError::Unsupported("no channels".into()));
        }
        if config.sample_rate == 0 {
            return Err(PluginError::Unsupported("a sample rate of 0".into()));
        }
        STRETCHER.set(Some(Stretcher::new(
            config.sample_rate,
            config.channels as usize,
        )));
        Ok(())
    }

    fn process(samples: Vec<f32>, at: Rate) -> Result<Stretched, PluginError> {
        STRETCHER.with_borrow_mut(|stretcher| {
            let stretcher = stretcher.as_mut().ok_or_else(not_prepared)?;
            Ok(stretched(stretcher.process(&samples, rate(at))))
        })
    }

    fn drain(at: Rate) -> Result<Stretched, PluginError> {
        STRETCHER.with_borrow_mut(|stretcher| {
            let stretcher = stretcher.as_mut().ok_or_else(not_prepared)?;
            Ok(stretched(stretcher.drain(rate(at))))
        })
    }

    fn reset() {
        STRETCHER.with_borrow_mut(|stretcher| {
            if let Some(stretcher) = stretcher {
                stretcher.reset();
            }
        });
    }

    /// The plugin has no parameters.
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
    world: "stretcher-plugin",
    });

    use super::Plugin;

    export!(Plugin);
}
