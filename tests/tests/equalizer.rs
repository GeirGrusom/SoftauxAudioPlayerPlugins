//! The equalizer's plugin package, prepared and run through the player's
//! Plugin Host: what the DSP chain is given by it.

use std::io::Cursor;
use std::time::Duration;

use softaux_equalizer_filters::{BANDS, CENTRES, Equalizer, Settings};
use softaux_plugin_host::component::check_component;
use softaux_plugin_host::dsp::{
    BlockOutcome, DspInstance, DspTimeLimits, ParamChange, ParamValue, StreamConfig, StreamInfo,
};
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::manifest::{ParamKind, PluginKind, Scale};
use softaux_plugin_host::package::{Package, PackageLimits, read_package};
use softaux_plugin_host::presets::{Preset, read_shipped};
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_tests::EQUALIZER_PACKAGE;
use wasmtime::component::Component;

const RATE: u32 = 48_000;
/// The largest block the tests announce.
const BLOCK: usize = 1024;
/// Time no call of a well-behaved plugin comes near, however busy the
/// machine is with other tests.
const PATIENT: Duration = Duration::from_secs(60);

/// The index of a band's parameter: the pre-amplifier is parameter 0.
const fn band(band: u32) -> u32 {
    band + 1
}

fn package() -> Package {
    read_package(Cursor::new(EQUALIZER_PACKAGE), &PackageLimits::default()).unwrap()
}

fn shipped_presets() -> Vec<Preset> {
    read_shipped(
        Cursor::new(EQUALIZER_PACKAGE),
        &package().manifest,
        &PackageLimits::default(),
    )
}

/// The parameters with every setting at 0, and then these set.
fn params(set: &[(u32, f32)]) -> Vec<ParamValue> {
    let mut params = vec![ParamValue::Number(0.0); 1 + BANDS];
    for (param, decibels) in set {
        params[*param as usize] = ParamValue::Number(*decibels);
    }
    params
}

/// The equalizer prepared for `channels` channels at 48 kHz with these
/// parameters, with the memory its manifest asks for.
fn prepared(channels: u32, params: &[ParamValue]) -> DspInstance {
    let package = package();
    let runtime = PluginRuntime::new(engine::new().unwrap()).unwrap();
    let component = Component::new(runtime.engine(), &package.component).unwrap();
    DspInstance::prepare(
        &runtime,
        &component,
        InstanceConfig {
            kind: PluginKind::Dsp,
            plugin: None,
            memory_ceiling: package.manifest.memory_mib.unwrap() as usize * 1024 * 1024,
            assets: Assets::none(),
        },
        StreamConfig {
            sample_rate: RATE,
            channels,
            max_block_frames: BLOCK as u32,
            max_output_frames: BLOCK as u32,
        },
        params,
        DspTimeLimits::default(),
    )
    .unwrap()
}

/// A sine of amplitude a quarter.
fn sine(frequency: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|frame| {
            let angle = 2.0 * std::f64::consts::PI * frequency * frame as f64 / f64::from(RATE);
            (0.25 * angle.sin()) as f32
        })
        .collect()
}

/// The level of a signal: the root of its mean square, in decibels.
fn level(samples: &[f32]) -> f64 {
    let mean = samples
        .iter()
        .map(|sample| f64::from(*sample).powi(2))
        .sum::<f64>()
        / samples.len() as f64;
    10.0 * mean.log10()
}

/// Runs mono audio through the instance in blocks of the largest size, with
/// no parameter changes, and returns what came out.
fn run(instance: &mut DspInstance, input: &[f32]) -> Vec<f32> {
    let mut output = input.to_vec();
    for block in output.chunks_mut(BLOCK) {
        let outcome = instance.process(block, &[], PATIENT).unwrap();
        assert_eq!(outcome, BlockOutcome::Processed);
    }
    output
}

/// The same audio through the filters library with these settings, as the
/// plugin is to render it.
fn reference(settings: &Settings, input: &[f32]) -> Vec<f32> {
    let mut output = input.to_vec();
    let frames = output.len();
    Equalizer::new(RATE, 1, settings).process(&mut output, frames, 0..frames);
    output
}

/// The furthest two signals are apart at any sample.
fn furthest_apart(one: &[f32], other: &[f32]) -> f32 {
    assert_eq!(one.len(), other.len());
    one.iter()
        .zip(other)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

// The package.

// nornheim: SOFT-59
#[test]
fn package_declares_a_dsp_plugin_with_a_preamp_and_ten_bands_in_decibels() {
    let manifest = package().manifest;

    let ids: Vec<&str> = manifest
        .params
        .iter()
        .map(|param| param.id.as_str())
        .collect();
    assert_eq!(
        (manifest.kind, ids),
        (
            PluginKind::Dsp,
            vec![
                "preamp", "band.31", "band.62", "band.125", "band.250", "band.500", "band.1k",
                "band.2k", "band.4k", "band.8k", "band.16k"
            ]
        )
    );
}

// nornheim: SOFT-59
#[test]
fn every_parameter_is_a_number_from_minus_12_to_12_db_in_steps_of_a_half_at_0() {
    let manifest = package().manifest;

    let others: Vec<&str> = manifest
        .params
        .iter()
        .filter(|param| {
            param.unit.as_deref() != Some("dB")
                || param.kind
                    != ParamKind::Float {
                        min: -12.0,
                        max: 12.0,
                        default: 0.0,
                        scale: Scale::Linear,
                        step: Some(0.5),
                    }
        })
        .map(|param| param.id.as_str())
        .collect();
    assert_eq!(others, [""; 0]);
}

// nornheim: SOFT-59
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package();

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// prepare

// nornheim: SOFT-59
#[test]
fn prepare_reports_no_latency_and_a_tail_of_a_quarter_of_a_second() {
    let instance = prepared(2, &params(&[]));

    assert_eq!(
        instance.info(),
        StreamInfo {
            latency_frames: 0,
            tail_frames: 12_000,
        }
    );
}

// process

// nornheim: SOFT-59
#[test]
fn flat_equalizer_returns_the_block_it_was_given() {
    let mut instance = prepared(1, &params(&[]));
    let input = sine(1000.0, 8 * BLOCK);

    let output = run(&mut instance, &input);

    assert!(output == input);
}

// nornheim: SOFT-59
#[test]
fn band_at_plus_12_db_from_prepare_raises_a_tone_at_its_centre_by_12_db() {
    let mut instance = prepared(1, &params(&[(band(5), 12.0)]));
    let input = sine(CENTRES[5], 48 * BLOCK);

    let output = run(&mut instance, &input);

    let half = input.len() / 2;
    let gain = level(&output[half..]) - level(&input[half..]);
    assert!((gain - 12.0).abs() < 0.1, "{gain} dB");
}

// nornheim: SOFT-59
#[test]
fn plugin_renders_what_the_filters_library_renders() {
    let set = [(0, -3.0), (band(0), 6.0), (band(4), -9.0), (band(9), 12.0)];
    let mut settings = Settings {
        preamp: -3.0,
        ..Settings::default()
    };
    settings.bands[0] = 6.0;
    settings.bands[4] = -9.0;
    settings.bands[9] = 12.0;
    let mut instance = prepared(1, &params(&set));
    // Several tones at once, so that every band has something to do.
    let input: Vec<f32> = (0..16 * BLOCK)
        .map(|frame| {
            [40.0, 500.0, 3000.0, 15_000.0]
                .iter()
                .map(|hz| sine(*hz, frame + 1)[frame] / 4.0)
                .sum()
        })
        .collect();

    let output = run(&mut instance, &input);

    // The arithmetic is the same; the sines and powers the coefficients are
    // worked out with may differ in their last digits between WebAssembly
    // and this machine.
    let apart = furthest_apart(&output, &reference(&settings, &input));
    assert!(apart < 1e-5, "{apart}");
}

// nornheim: SOFT-59
#[test]
fn second_channel_is_filtered_as_the_first_is() {
    let mut instance = prepared(2, &params(&[(band(5), 12.0)]));
    let tone = sine(CENTRES[5], BLOCK);
    let mut block = [tone.clone(), tone].concat();

    instance.process(&mut block, &[], PATIENT).unwrap();

    assert!(block[..BLOCK] == block[BLOCK..]);
}

// nornheim: SOFT-59
#[test]
fn change_at_a_frame_leaves_the_frames_before_it_as_they_were() {
    let mut instance = prepared(1, &params(&[]));
    let input = sine(CENTRES[5], BLOCK);
    let mut block = input.clone();

    let change = ParamChange {
        param: band(5),
        value: ParamValue::Number(12.0),
        offset: 600,
    };
    instance.process(&mut block, &[change], PATIENT).unwrap();

    assert!(block[..600] == input[..600]);
}

// nornheim: SOFT-59
#[test]
fn change_at_a_frame_is_heard_from_that_frame_on() {
    let mut instance = prepared(1, &params(&[]));
    let input = sine(CENTRES[5], BLOCK);
    let mut block = input.clone();

    let change = ParamChange {
        param: band(5),
        value: ParamValue::Number(12.0),
        offset: 600,
    };
    instance.process(&mut block, &[change], PATIENT).unwrap();

    // Raised by a little at first: the setting is approached.
    let gain = level(&block[800..]) - level(&input[800..]);
    assert!(gain > 1.0, "{gain} dB");
}

// nornheim: SOFT-59
#[test]
fn block_with_changes_is_rendered_as_the_filters_library_renders_them() {
    let mut instance = prepared(1, &params(&[]));
    let input = sine(CENTRES[5], 4 * BLOCK);
    let mut output = input.clone();
    let changes = [
        // Given out of order: they hold in the order of their frames.
        ParamChange {
            param: 0,
            value: ParamValue::Number(-6.0),
            offset: 700,
        },
        ParamChange {
            param: band(5),
            value: ParamValue::Number(9.0),
            offset: 100,
        },
    ];
    for (index, block) in output.chunks_mut(BLOCK).enumerate() {
        let changes: &[ParamChange] = if index == 1 { &changes } else { &[] };
        instance.process(block, changes, PATIENT).unwrap();
    }

    let mut expected = input;
    let frames = expected.len();
    let mut equalizer = Equalizer::new(RATE, 1, &Settings::default());
    equalizer.process(&mut expected, frames, 0..BLOCK + 100);
    equalizer.set_band(5, 9.0);
    equalizer.process(&mut expected, frames, BLOCK + 100..BLOCK + 700);
    equalizer.set_preamp(-6.0);
    equalizer.process(&mut expected, frames, BLOCK + 700..frames);
    let apart = furthest_apart(&output, &expected);
    assert!(apart < 1e-5, "{apart}");
}

// nornheim: SOFT-59
#[test]
fn blocks_of_every_length_come_back_the_length_they_went_in() {
    let mut instance = prepared(2, &params(&[(band(3), 6.0)]));

    let wrong: Vec<usize> = (1..=BLOCK)
        .filter(|&frames| {
            let mut block = vec![0.1; 2 * frames];
            instance.process(&mut block, &[], PATIENT).unwrap() != BlockOutcome::Processed
        })
        .collect();

    assert_eq!(wrong, [0usize; 0]);
}

// nornheim: SOFT-59
#[test]
fn memory_of_the_plugin_is_the_same_after_a_long_run_with_changes_as_before_it() {
    let mut instance = prepared(2, &params(&[(band(2), 6.0)]));
    let before = instance.sandbox().memory_bytes();

    // The host refuses the plugin more memory once it is prepared, and a
    // plugin that asks fails: every call is checked to have been processed.
    for round in 0..2000u32 {
        let mut block = vec![0.1; 2 * BLOCK];
        let changes: Vec<ParamChange> = (0..(round % 64))
            .map(|change| ParamChange {
                param: change % 11,
                value: ParamValue::Number((change % 24) as f32 - 12.0),
                offset: change * 16,
            })
            .collect();
        assert_eq!(
            instance.process(&mut block, &changes, PATIENT),
            Ok(BlockOutcome::Processed)
        );
    }

    assert_eq!(instance.sandbox().memory_bytes(), before);
}

// reset and state

// nornheim: SOFT-59
#[test]
fn output_after_a_reset_is_that_of_a_newly_prepared_instance() {
    let settings = params(&[(band(0), 12.0), (band(5), -6.0)]);
    let input = sine(60.0, 4 * BLOCK);
    let fresh = run(&mut prepared(1, &settings), &input);

    let mut instance = prepared(1, &settings);
    run(&mut instance, &sine(900.0, 4 * BLOCK));
    instance.reset().unwrap();
    let after_reset = run(&mut instance, &input);

    assert!(after_reset == fresh);
}

// nornheim: SOFT-59
#[test]
fn saved_state_is_nothing() {
    let mut instance = prepared(1, &params(&[(band(5), 6.0)]));

    assert_eq!(instance.save_state().unwrap(), Vec::<u8>::new());
}

// nornheim: SOFT-59
#[test]
fn loading_the_state_it_saved_succeeds() {
    let mut instance = prepared(1, &params(&[(band(5), 6.0)]));
    let state = instance.save_state().unwrap();

    assert_eq!(instance.load_state(&state), Ok(()));
}

// Presets.

// nornheim: SOFT-59
#[test]
fn package_ships_ten_presets_which_the_host_reads_by_name() {
    let names: Vec<String> = shipped_presets()
        .into_iter()
        .map(|preset| preset.name)
        .collect();

    assert_eq!(
        names,
        [
            "Bass boost",
            "Flat",
            "Hip hop",
            "Jazz",
            "Loudness",
            "Metal",
            "Rock",
            "Someone else's headphones",
            "Treble boost",
            "Vocal"
        ]
    );
}

// nornheim: SOFT-59
#[test]
fn every_shipped_preset_sets_all_eleven_parameters() {
    let short: Vec<(String, usize)> = shipped_presets()
        .into_iter()
        .map(|preset| (preset.name, preset.values.len()))
        .filter(|(_, values)| *values != 1 + BANDS)
        .collect();

    assert_eq!(short, []);
}

/// The settings a preset makes.
fn settings_of(preset: &Preset) -> Settings {
    let value = |id: &str| {
        preset
            .values
            .iter()
            .find(|(param, _)| param == id)
            .and_then(|(_, value)| match value {
                ParamValue::Number(decibels) => Some(*decibels),
                _ => None,
            })
            .unwrap_or(0.0)
    };
    let ids = [
        "band.31", "band.62", "band.125", "band.250", "band.500", "band.1k", "band.2k", "band.4k",
        "band.8k", "band.16k",
    ];
    Settings {
        preamp: value("preamp"),
        bands: ids.map(value),
    }
}

// nornheim: SOFT-59
#[test]
fn no_shipped_preset_makes_any_pitch_louder_than_it_was() {
    // At the sample rates music comes in, from 20 Hz to 20 kHz.
    let louder: Vec<(String, u32)> = shipped_presets()
        .iter()
        .flat_map(|preset| {
            [44_100, 48_000, 96_000]
                .into_iter()
                .filter_map(move |rate| {
                    let equalizer = Equalizer::new(rate, 1, &settings_of(preset));
                    let peak = (0..=480)
                        .map(|point| equalizer.response(20.0 * 2f64.powf(f64::from(point) / 48.0)))
                        .fold(f64::MIN, f64::max);
                    (peak > 0.0).then(|| (preset.name.clone(), rate))
                })
        })
        .collect();

    assert_eq!(louder, []);
}

// nornheim: SOFT-59
#[test]
fn flat_preset_sets_everything_to_0() {
    let flat = shipped_presets()
        .into_iter()
        .find(|preset| preset.name == "Flat")
        .unwrap();

    assert_eq!(settings_of(&flat), Settings::default());
}
