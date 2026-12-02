//! How fast the packaged FLAC plugin decodes, and the packaged tempo and pitch plugin
//! stretches, inside the Plugin Host.
//!
//! Timing depends on the machine, so these are run on request:
//!
//! ```text
//! ci/fetch-test-files.sh
//! cargo test -p softaux-plugin-tests --test speed -- --ignored --nocapture
//! ```

use std::fs::File;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::Instant;

use softaux_plugin_host::decoder::{
    DecoderInstance, DecoderLimits, DecoderTimeLimits, OpenConfig, SourceHint,
};
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::manifest::PluginKind;
use softaux_plugin_host::package::{PackageLimits, read_package};
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_host::stretcher::{Rate, StretchConfig, StretcherInstance, StretcherTimeLimits};
use softaux_plugin_tests::{FLAC_PACKAGE, TEMPO_PACKAGE};
use wasmtime::component::Component;

/// A file of the IETF test suite's standard set, by its number.
fn test_file(number: u32) -> PathBuf {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test-files/subset");
    let prefix = format!("{number:02} - ");
    std::fs::read_dir(directory)
        .expect("the test files are missing: run ci/fetch-test-files.sh")
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .expect("a file of that number")
}

/// Decodes the file to its end and returns how many times faster than it
/// plays that was.
fn times_real_time(number: u32) -> f64 {
    let package = read_package(Cursor::new(FLAC_PACKAGE), &PackageLimits::default()).unwrap();
    let runtime = PluginRuntime::new(engine::new().unwrap()).unwrap();
    let component = Component::new(runtime.engine(), &package.component).unwrap();
    let mut decoder = DecoderInstance::new(
        &runtime,
        &component,
        InstanceConfig {
            kind: PluginKind::Decoder,
            plugin: None,
            memory_ceiling: 64 * 1024 * 1024,
            assets: Assets::none(),
        },
        DecoderLimits::default(),
        DecoderTimeLimits::default(),
    )
    .unwrap();
    let hint = SourceHint {
        extension: Some("flac".into()),
        media_type: None,
    };
    let config = OpenConfig {
        output_sample_rate: 48_000,
        output_channels: 2,
        subsong: 0,
        metadata_only: false,
    };

    let started = Instant::now();
    let info = decoder
        .open(
            Box::new(File::open(test_file(number)).unwrap()),
            &hint,
            config,
            &[],
        )
        .unwrap();
    let mut frames = 0u64;
    loop {
        let block = decoder.decode(4096).unwrap();
        if block.is_empty() {
            break;
        }
        frames += (block.len() / info.channels as usize) as u64;
    }
    let taken = started.elapsed().as_secs_f64();
    let lasts = frames as f64 / f64::from(info.sample_rate);
    let speed = lasts / taken;
    println!(
        "file {number}: {lasts:.1} s of {} Hz, {} channels, {} bits decoded in {:.0} ms: {speed:.0} times real time",
        info.sample_rate,
        info.channels,
        info.bits_per_sample.unwrap_or(0),
        taken * 1000.0
    );
    speed
}

// nornheim: SOFT-46
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn cd_quality_stereo_decodes_at_a_hundred_times_real_time_or_better() {
    let speed = times_real_time(1);

    assert!(speed >= 100.0, "{speed:.0} times real time");
}

// nornheim: SOFT-46
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn high_resolution_stereo_decodes_at_fifty_times_real_time_or_better() {
    let speed = times_real_time(28);

    assert!(speed >= 50.0, "{speed:.0} times real time");
}

/// Stretches a minute of stereo at 48 kHz, in the blocks the player gives,
/// and returns how many times faster than the audio plays that was.
fn stretches_times_real_time(rate: Rate) -> f64 {
    const SAMPLE_RATE: u32 = 48_000;
    const BLOCK: usize = 4096;
    const SECONDS: usize = 60;

    let package = read_package(Cursor::new(TEMPO_PACKAGE), &PackageLimits::default()).unwrap();
    let runtime = PluginRuntime::new(engine::new().unwrap()).unwrap();
    let component = Component::new(runtime.engine(), &package.component).unwrap();
    let mut stretcher = StretcherInstance::prepare(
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
            channels: 2,
            max_block_frames: BLOCK as u32,
        },
        &[],
        StretcherTimeLimits::default(),
    )
    .unwrap();
    // A chord in one channel and another in the other: every block has
    // peaks to find and phases to work out.
    let tone = |frequency: f64, frame: usize| {
        (0.2 * (std::f64::consts::TAU * frequency * frame as f64 / f64::from(SAMPLE_RATE)).sin())
            as f32
    };
    let block: Vec<f32> = (0..BLOCK)
        .map(|frame| tone(220.0, frame) + tone(277.2, frame) + tone(329.6, frame))
        .chain((0..BLOCK).map(|frame| tone(440.0, frame) + tone(659.3, frame)))
        .collect();
    let blocks = SECONDS * SAMPLE_RATE as usize / BLOCK;

    let started = Instant::now();
    let mut frames = 0usize;
    for _ in 0..blocks {
        frames += stretcher.process(&block, rate).unwrap().samples.len() / 2;
    }
    let taken = started.elapsed().as_secs_f64();
    // What the listener hears is what comes out: that is the audio the
    // stretcher has to keep ahead of.
    let lasts = frames as f64 / f64::from(SAMPLE_RATE);
    let speed = lasts / taken;
    println!(
        "tempo {}, pitch {}: {lasts:.1} s of stereo at 48 kHz made in {:.0} ms: {speed:.0} times real time",
        rate.tempo,
        rate.pitch,
        taken * 1000.0
    );
    speed
}

// nornheim: SOFT-69/AC7
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn stereo_at_a_changed_tempo_is_stretched_at_twenty_times_real_time_or_better() {
    let speed = stretches_times_real_time(Rate {
        tempo: 0.8,
        pitch: 1.0,
    });

    assert!(speed >= 20.0, "{speed:.0} times real time");
}

// nornheim: SOFT-69/AC7
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn stereo_raised_an_octave_is_stretched_at_twenty_times_real_time_or_better() {
    // The most work the player asks for: the highest pitch it sets.
    let speed = stretches_times_real_time(Rate {
        tempo: 1.0,
        pitch: 2.0,
    });

    assert!(speed >= 20.0, "{speed:.0} times real time");
}
