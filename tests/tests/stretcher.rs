//! The time stretcher's plugin package, prepared and run through the
//! player's Plugin Host: what the player is given by it. Every block is
//! checked by the host before it gets here.

use std::f64::consts::PI;
use std::io::Cursor;

use softaux_plugin_host::component::check_component;
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::manifest::PluginKind;
use softaux_plugin_host::package::{Package, PackageLimits, read_package};
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_host::stretcher::{
    Rate, StretchConfig, Stretched, StretcherInstance, StretcherTimeLimits,
};
use softaux_plugin_tests::STRETCHER_PACKAGE;
use wasmtime::component::Component;

const SAMPLE_RATE: u32 = 48_000;
/// Frames given at a time, as the player gives them.
const BLOCK: usize = 4096;

fn package() -> Package {
    read_package(Cursor::new(STRETCHER_PACKAGE), &PackageLimits::default()).unwrap()
}

fn at(tempo: f32, pitch: f32) -> Rate {
    Rate { tempo, pitch }
}

/// The stretcher prepared for one channel at 48 kHz, with the memory its
/// manifest asks for.
fn prepared() -> StretcherInstance {
    let package = package();
    let runtime = PluginRuntime::new(engine::new().unwrap()).unwrap();
    let component = Component::new(runtime.engine(), &package.component).unwrap();
    StretcherInstance::prepare(
        &runtime,
        &component,
        InstanceConfig {
            kind: PluginKind::Stretcher,
            plugin: None,
            memory_ceiling: package.manifest.memory_mib.unwrap() as usize * 1024 * 1024,
            assets: Assets::none(),
        },
        StretchConfig {
            sample_rate: SAMPLE_RATE,
            channels: 1,
            max_block_frames: BLOCK as u32,
        },
        &[],
        StretcherTimeLimits::default(),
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

/// Gives the instance `input` block by block and returns the blocks it gave
/// back.
fn processed(instance: &mut StretcherInstance, input: &[f32], rate: Rate) -> Vec<Stretched> {
    input
        .chunks(BLOCK)
        .map(|block| instance.process(block, rate).unwrap())
        .collect()
}

/// Asks the instance for what it holds, as the player does: until it
/// returns no frames.
fn drained(instance: &mut StretcherInstance, rate: Rate) -> Vec<Stretched> {
    let mut blocks = Vec::new();
    loop {
        let block = instance.drain(rate).unwrap();
        if block.samples.is_empty() {
            return blocks;
        }
        blocks.push(block);
    }
}

fn samples(blocks: &[Stretched]) -> Vec<f32> {
    blocks
        .iter()
        .flat_map(|block| block.samples.iter().copied())
        .collect()
}

/// Everything the instance returns for `input`, to the end.
fn run(instance: &mut StretcherInstance, input: &[f32], rate: Rate) -> Vec<f32> {
    let mut blocks = processed(instance, input, rate);
    blocks.extend(drained(instance, rate));
    samples(&blocks)
}

/// `input` through a newly prepared instance.
fn stretched(input: &[f32], rate: Rate) -> Vec<f32> {
    run(&mut prepared(), input, rate)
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

// nornheim: SOFT-69/AC2
#[test]
fn package_declares_a_stretcher_with_no_parameters() {
    let manifest = package().manifest;

    assert_eq!(
        (manifest.kind, manifest.params.len()),
        (PluginKind::Stretcher, 0)
    );
}

// nornheim: SOFT-69/AC2
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package();

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// Tempo.

// nornheim: SOFT-69/AC3
#[test]
fn tone_at_half_tempo_comes_back_twice_as_long() {
    let out = stretched(&tone(440.0, 2.0), at(0.5, 1.0));

    assert_within("the length", out.len() as f64, 192_000.0, 4.0);
}

// nornheim: SOFT-69/AC3
#[test]
fn tone_at_half_tempo_comes_back_at_the_same_frequency() {
    let out = stretched(&tone(440.0, 2.0), at(0.5, 1.0));

    assert_within("the frequency", frequency_of(middle(&out)), 440.0, 1.0);
}

// nornheim: SOFT-69/AC3
#[test]
fn tone_at_half_tempo_comes_back_at_the_same_level() {
    let out = stretched(&tone(440.0, 2.0), at(0.5, 1.0));

    assert_within("the level", level_of(middle(&out)), TONE_LEVEL, 1.0);
}

// Pitch.

// nornheim: SOFT-69/AC4
#[test]
fn tone_at_a_pitch_of_two_comes_back_as_long_as_it_went_in() {
    let out = stretched(&tone(440.0, 2.0), at(1.0, 2.0));

    assert_within("the length", out.len() as f64, 96_000.0, 4.0);
}

// nornheim: SOFT-69/AC4
#[test]
fn tone_at_a_pitch_of_two_comes_back_an_octave_higher() {
    let out = stretched(&tone(440.0, 2.0), at(1.0, 2.0));

    assert_within("the frequency", frequency_of(middle(&out)), 880.0, 2.0);
}

// drain

// nornheim: SOFT-69/AC5
#[test]
fn drain_gives_the_audio_still_held_when_the_input_ends() {
    let mut instance = prepared();
    let input = tone(440.0, 2.0);
    let before = samples(&processed(&mut instance, &input, at(0.75, 1.0))).len();

    let held = samples(&drained(&mut instance, at(0.75, 1.0))).len();

    // Two seconds at three quarters of the tempo are 128 000 frames.
    assert_within("the length", (before + held) as f64, 128_000.0, 4.0);
}

// nornheim: SOFT-69/AC5
#[test]
fn length_over_a_minute_is_the_inputs_divided_by_the_tempo() {
    let out = stretched(&tone(440.0, 60.0), at(1.25, 0.8));

    assert_within("the length", out.len() as f64, 2_304_000.0, 100.0);
}

// reset

// nornheim: SOFT-69/AC6
#[test]
fn output_after_a_reset_is_that_of_a_newly_prepared_instance() {
    let input = tone(440.0, 1.0);
    let mut instance = prepared();
    processed(&mut instance, &tone(1000.0, 0.5), at(0.8, 1.2));

    instance.reset().unwrap();

    assert_eq!(
        run(&mut instance, &input, at(0.8, 1.2)),
        stretched(&input, at(0.8, 1.2))
    );
}
