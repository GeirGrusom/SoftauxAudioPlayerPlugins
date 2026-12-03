//! The tempo and pitch plugin's package, prepared and run through the
//! player's Plugin Host: what the DSP chain is given by it. Every block is
//! checked by the host before it gets here.

use std::f64::consts::PI;
use std::io::Cursor;
use std::time::Duration;

use softaux_plugin_host::component::check_component;
use softaux_plugin_host::dsp::{
    BlockOutcome, DspInstance, DspTimeLimits, ParamChange, ParamValue, StreamConfig, StreamInfo,
};
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::manifest::{ParamKind, PluginKind, Scale};
use softaux_plugin_host::package::{Package, PackageLimits, read_package};
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_tests::TEMPO_PACKAGE;
use wasmtime::component::Component;

const SAMPLE_RATE: u32 = 48_000;
/// Frames given at a time, and the most taken back at a time.
const BLOCK: usize = 1024;
/// Time no call of a well-behaved plugin comes near, however busy the
/// machine is with other tests.
const PATIENT: Duration = Duration::from_secs(60);

/// The parameters, in manifest order.
const PARAM_TEMPO: u32 = 0;
const PARAM_PITCH: u32 = 1;

fn package() -> Package {
    read_package(Cursor::new(TEMPO_PACKAGE), &PackageLimits::default()).unwrap()
}

/// The plugin prepared for one channel at 48 kHz at this tempo, with the
/// pitch raised by this many semitones, and with the memory its manifest
/// asks for.
fn prepared(tempo: f32, semitones: f32) -> DspInstance {
    prepared_for(1, tempo, semitones)
}

/// The same for this many channels.
fn prepared_for(channels: u32, tempo: f32, semitones: f32) -> DspInstance {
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
            sample_rate: SAMPLE_RATE,
            channels,
            max_block_frames: BLOCK as u32,
            max_output_frames: BLOCK as u32,
        },
        &[ParamValue::Number(tempo), ParamValue::Number(semitones)],
        DspTimeLimits::default(),
    )
    .unwrap()
}

/// A tone of `seconds` at `frequency`, at half of full scale.
fn tone(frequency: f64, seconds: f64) -> Vec<f32> {
    let frames = (seconds * f64::from(SAMPLE_RATE)) as usize;
    (0..frames)
        .map(|frame| {
            (0.5 * (2.0 * PI * frequency * frame as f64 / f64::from(SAMPLE_RATE)).sin()) as f32
        })
        .collect()
}

/// What came of a run.
#[derive(Debug, PartialEq)]
struct Run {
    samples: Vec<f32>,
    /// Frames the plugin read, in total.
    read: usize,
}

/// Gives the instance `input` as the player's chain gives an effect audio:
/// a block at a time, with the frames it did not read given again at the
/// start of the next. `changes` come with the first block.
fn given(instance: &mut DspInstance, input: &[f32], changes: &[ParamChange]) -> Run {
    let mut run = Run {
        samples: Vec::new(),
        read: 0,
    };
    let mut changes = changes;
    let mut buffer = [0.0f32; BLOCK];
    while run.read < input.len() {
        let frames = (input.len() - run.read).min(BLOCK);
        buffer[..frames].copy_from_slice(&input[run.read..][..frames]);
        let processed = instance
            .process_frames(&mut buffer, frames, changes, PATIENT)
            .unwrap();
        assert_eq!(processed.outcome, BlockOutcome::Processed);
        run.read += processed.frames_read;
        run.samples
            .extend_from_slice(&buffer[..processed.frames_written]);
        changes = &[];
    }
    run
}

/// `input` through a newly prepared instance, followed by the silence the
/// plugin says brings the last of it out: the frames that are its audio,
/// which are as many as it has divided by the tempo.
fn played(input: &[f32], tempo: f32, semitones: f32) -> Vec<f32> {
    let mut instance = prepared(tempo, semitones);
    let info = instance.info();
    let mut followed = input.to_vec();
    followed.resize(
        input.len() + (info.latency_frames + info.tail_frames) as usize,
        0.0,
    );
    let run = given(&mut instance, &followed, &[]);
    let frames = (input.len() as f64 / f64::from(tempo)).round() as usize;
    run.samples[..frames].to_vec()
}

/// The middle half of a signal: away from where it starts and stops.
fn middle(samples: &[f32]) -> &[f32] {
    &samples[samples.len() / 4..samples.len() * 3 / 4]
}

/// The frequency of a tone, from how often it crosses zero going up.
fn frequency_of(samples: &[f32]) -> f64 {
    let crossings: Vec<f64> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] < 0.0 && pair[1] >= 0.0)
        // Where between the two samples the crossing is.
        .map(|(index, pair)| index as f64 + f64::from(-pair[0] / (pair[1] - pair[0])))
        .collect();
    let periods = (crossings.len() - 1) as f64;
    periods * f64::from(SAMPLE_RATE) / (crossings[crossings.len() - 1] - crossings[0])
}

/// The level of a signal: the root of its mean square, in decibels.
fn level_of(samples: &[f32]) -> f64 {
    let mean = samples
        .iter()
        .map(|sample| f64::from(*sample).powi(2))
        .sum::<f64>()
        / samples.len() as f64;
    10.0 * mean.log10()
}

/// The level of a tone at half of full scale.
const TONE_LEVEL: f64 = -9.03;

fn assert_within(what: &str, value: f64, expected: f64, tolerance: f64) {
    assert!(
        (value - expected).abs() <= tolerance,
        "{what} is {value}; {expected} was expected, to within {tolerance}"
    );
}

// The package.

// nornheim: SOFT-78/AC5
#[test]
fn package_declares_an_effect_whose_parameters_are_the_tempo_and_the_pitch() {
    let manifest = package().manifest;

    let ids: Vec<&str> = manifest
        .params
        .iter()
        .map(|param| param.id.as_str())
        .collect();
    assert_eq!(
        (manifest.kind, ids),
        (PluginKind::Dsp, vec!["tempo", "pitch"])
    );
}

// nornheim: SOFT-78/AC5
#[test]
fn tempo_is_a_number_from_a_half_to_2_at_1() {
    let manifest = package().manifest;

    assert_eq!(
        manifest.params[0].kind,
        ParamKind::Float {
            min: 0.5,
            max: 2.0,
            default: 1.0,
            scale: Scale::Logarithmic,
            step: Some(0.01),
        }
    );
}

// nornheim: SOFT-78/AC5
#[test]
fn pitch_is_a_number_of_semitones_from_minus_12_to_12_at_0() {
    let manifest = package().manifest;

    assert_eq!(
        (
            manifest.params[1].unit.as_deref(),
            manifest.params[1].kind.clone()
        ),
        (
            Some("semitones"),
            ParamKind::Float {
                min: -12.0,
                max: 12.0,
                default: 0.0,
                scale: Scale::Linear,
                step: Some(0.1),
            }
        )
    );
}

// nornheim: SOFT-78/AC5
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package();

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// prepare

// nornheim: SOFT-78/AC2
#[test]
fn prepare_reports_what_it_holds_at_48_khz_as_its_latency_and_two_windows_as_its_tail() {
    let instance = prepared(1.0, 0.0);

    // Half a window of 2048 frames and a quarter of one; two windows and
    // what the reading takes.
    assert_eq!(
        instance.info(),
        StreamInfo {
            latency_frames: 1536,
            tail_frames: 4128,
        }
    );
}

// Tempo.

// nornheim: SOFT-78/AC2
#[test]
fn frames_returned_at_half_tempo_are_twice_those_read() {
    let run = given(&mut prepared(0.5, 0.0), &tone(440.0, 10.0), &[]);

    // To within what it holds: two windows.
    assert_within(
        "the length",
        run.samples.len() as f64,
        2.0 * run.read as f64,
        4096.0,
    );
}

// nornheim: SOFT-78/AC4
#[test]
fn tone_at_half_tempo_comes_back_at_the_same_frequency() {
    let out = played(&tone(440.0, 2.0), 0.5, 0.0);

    assert_within("the frequency", frequency_of(middle(&out)), 440.0, 1.0);
}

// nornheim: SOFT-78/AC4
#[test]
fn tone_at_half_tempo_comes_back_at_the_same_level() {
    let out = played(&tone(440.0, 2.0), 0.5, 0.0);

    assert_within("the level", level_of(middle(&out)), TONE_LEVEL, 1.0);
}

// nornheim: SOFT-78/AC2
#[test]
fn tempo_changed_with_a_block_holds_from_that_block() {
    let mut instance = prepared(1.0, 0.0);
    given(&mut instance, &tone(440.0, 1.0), &[]);
    let change = ParamChange {
        param: PARAM_TEMPO,
        offset: 0,
        value: ParamValue::Number(2.0),
    };

    let run = given(&mut instance, &tone(440.0, 10.0), &[change]);

    assert_within(
        "the length",
        run.samples.len() as f64,
        run.read as f64 / 2.0,
        4096.0,
    );
}

// Pitch.

// nornheim: SOFT-78/AC4
#[test]
fn frames_returned_with_the_pitch_raised_an_octave_are_those_read() {
    let run = given(&mut prepared(1.0, 12.0), &tone(440.0, 10.0), &[]);

    assert_within(
        "the length",
        run.samples.len() as f64,
        run.read as f64,
        4096.0,
    );
}

// nornheim: SOFT-78/AC4
#[test]
fn tone_with_the_pitch_raised_12_semitones_comes_back_an_octave_higher() {
    let out = played(&tone(440.0, 2.0), 1.0, 12.0);

    assert_within("the frequency", frequency_of(middle(&out)), 880.0, 2.0);
}

// nornheim: SOFT-78/AC4
#[test]
fn audio_with_tempo_and_pitch_as_they_are_comes_back_as_it_went_in() {
    let input = tone(440.0, 1.0);

    let out = played(&input, 1.0, 0.0);

    let worst = out
        .iter()
        .zip(&input)
        .map(|(out, input)| (out - input).abs())
        .fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "the largest difference was {worst}");
}

// Memory.

// nornheim: SOFT-78/AC3
#[test]
fn memory_of_the_plugin_is_the_same_after_a_long_stereo_run_at_changing_settings_as_before_it() {
    let mut instance = prepared_for(2, 1.0, 0.0);
    let before = instance.sandbox().memory_bytes();
    let block = [tone(440.0, 1.0), tone(660.0, 1.0)].map(|tone| tone[..BLOCK].to_vec());

    // The host refuses the plugin more memory once it is prepared, and a
    // plugin that asks fails: every call is checked to have been processed.
    for (tempo, semitones) in [
        (0.5, 12.0),
        (2.0, -12.0),
        (1.3, 3.5),
        (1.0, 0.0),
        (0.7, -5.0),
    ] {
        let changes = [
            ParamChange {
                param: PARAM_TEMPO,
                offset: 0,
                value: ParamValue::Number(tempo),
            },
            ParamChange {
                param: PARAM_PITCH,
                offset: 0,
                value: ParamValue::Number(semitones),
            },
        ];
        for _ in 0..200 {
            let mut buffer = block.concat();
            let processed = instance
                .process_frames(&mut buffer, BLOCK, &changes, PATIENT)
                .unwrap();
            assert_eq!(processed.outcome, BlockOutcome::Processed);
        }
    }

    assert_eq!(instance.sandbox().memory_bytes(), before);
}

// reset

// nornheim: SOFT-78
#[test]
fn output_after_a_reset_is_that_of_a_newly_prepared_instance() {
    let input = tone(440.0, 1.0);
    let mut instance = prepared(0.8, 2.0);
    given(&mut instance, &tone(1000.0, 0.5), &[]);

    instance.reset().unwrap();

    assert_eq!(
        given(&mut instance, &input, &[]),
        given(&mut prepared(0.8, 2.0), &input, &[])
    );
}
