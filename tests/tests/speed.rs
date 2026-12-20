//! How fast the packaged FLAC, MP3, Opus, DSD and WAV plugins decode, and the packaged
//! tempo and pitch plugin makes audio, inside the Plugin Host.
//!
//! Timing depends on the machine, so these are run on request:
//!
//! ```text
//! ci/fetch-test-files.sh
//! ci/fetch-opus-test-files.sh
//! cargo test -p softaux-plugin-tests --test speed -- --ignored --nocapture
//! ```

use std::fs::File;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use softaux_ogg_testing::{PageSpec, Piece};
use softaux_plugin_host::decoder::{
    DecoderInstance, DecoderLimits, DecoderTimeLimits, OpenConfig, SourceHint,
};
use softaux_plugin_host::dsp::{DspInstance, DspTimeLimits, ParamValue, StreamConfig};
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::manifest::PluginKind;
use softaux_plugin_host::package::{PackageLimits, read_package};
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_tests::{
    DSD_PACKAGE, FLAC_PACKAGE, MP3_PACKAGE, OPUS_PACKAGE, TEMPO_PACKAGE, WAV_PACKAGE,
};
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

/// Decodes five minutes of MP3, 44.1 kHz stereo at 128 kbit/s, to its end
/// and returns how many times faster than it plays that was. The file is
/// one of the MP3 library's committed test files, a second long, 300 times
/// over.
fn mp3_times_real_time() -> f64 {
    let second = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../mp3/decoder/tests/files/tones-44100-stereo-cbr-bare.mp3"),
    )
    .unwrap();
    let file = second.repeat(300);
    let package = read_package(Cursor::new(MP3_PACKAGE), &PackageLimits::default()).unwrap();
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
        extension: Some("mp3".into()),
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
        .open(Box::new(Cursor::new(file)), &hint, config, &[])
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
        "MP3: {lasts:.1} s of {} Hz, {} channels decoded in {:.0} ms: {speed:.0} times real time",
        info.sample_rate,
        info.channels,
        taken * 1000.0
    );
    speed
}

// nornheim: SOFT-98
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn mp3_stereo_decodes_at_a_hundred_times_real_time_or_better() {
    let speed = mp3_times_real_time();

    assert!(speed >= 100.0, "{speed:.0} times real time");
}

/// One of the test streams of the Opus standard as an Opus file in stereo:
/// the packets as they are, thirty to a page.
fn opus_test_stream(number: u32) -> Vec<u8> {
    const SERIAL: u32 = 0x0b05_0003;
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../opus-test-files/testvector{number:02}.bit"));
    let bytes = std::fs::read(&path)
        .expect("the test streams are missing: run ci/fetch-opus-test-files.sh");
    // Each packet is written as its length, four bytes that are not the
    // packet's, and its bytes.
    let mut packets = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        packets.push(&bytes[at + 8..at + 8 + length]);
        at += 8 + length;
    }

    // Version 1, two channels, nothing to leave out at the start, 48 kHz,
    // no gain, and the layout of one stream.
    let mut head = b"OpusHead\x01\x02\0\0".to_vec();
    head.extend(48_000u32.to_le_bytes());
    head.extend([0, 0, 0]);
    let mut file = PageSpec::new(SERIAL, 0, &[Piece::End(&head)])
        .first()
        .bytes();
    file.extend(PageSpec::new(SERIAL, 1, &[Piece::End(b"OpusTags\0\0\0\0\0\0\0\0")]).bytes());
    let mut granule = 0;
    for (index, group) in packets.chunks(30).enumerate() {
        granule += group
            .iter()
            .map(|packet| softaux_opus::packet_frames(packet).unwrap_or(0) as u64)
            .sum::<u64>();
        let pieces: Vec<_> = group.iter().map(|packet| Piece::End(packet)).collect();
        file.extend(
            PageSpec::new(SERIAL, 2 + index as u32, &pieces)
                .granule(granule)
                .bytes(),
        );
    }
    file
}

/// Decodes a test stream of the Opus standard to its end and returns how
/// many times faster than it plays that was.
fn opus_times_real_time(number: u32) -> f64 {
    let file = opus_test_stream(number);
    let package = read_package(Cursor::new(OPUS_PACKAGE), &PackageLimits::default()).unwrap();
    let runtime = PluginRuntime::new(engine::new().unwrap()).unwrap();
    let component = Component::new(runtime.engine(), &package.component).unwrap();
    let mut decoder = DecoderInstance::new(
        &runtime,
        &component,
        InstanceConfig {
            kind: PluginKind::Decoder,
            plugin: None,
            memory_ceiling: package.manifest.memory_mib.unwrap() as usize * 1024 * 1024,
            assets: Assets::none(),
        },
        DecoderLimits::default(),
        DecoderTimeLimits::default(),
    )
    .unwrap();
    let hint = SourceHint {
        extension: Some("opus".into()),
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
        .open(Box::new(Cursor::new(file)), &hint, config, &[])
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
        "Opus test stream {number}: {lasts:.1} s of {} channels decoded in {:.0} ms: {speed:.0} times real time",
        info.channels,
        taken * 1000.0
    );
    speed
}

// nornheim: SOFT-123/AC2
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn slowest_opus_test_stream_decodes_in_stereo_at_a_hundred_times_real_time_or_better() {
    // The twelve streams between them hold every mode of the format, at
    // every bandwidth and packet length.
    let slowest = (1..=12).map(opus_times_real_time).fold(f64::MAX, f64::min);

    assert!(slowest >= 100.0, "{slowest:.0} times real time");
}

/// Converts `seconds` of DSD in two channels, at `times` the rate of
/// DSD64, to PCM at 88.2 kHz, and returns how many times faster than it
/// plays that was. The bits are noise: the conversion is look-ups and
/// sums, which take as long whatever the bits are.
fn dsd_times_real_time(times: u32, seconds: u32) -> f64 {
    let rate = 2_822_400 * times;
    let samples = u64::from(rate) * u64::from(seconds);
    let mut header = softaux_dsd_testing::File::new(
        rate,
        vec![Vec::new(), Vec::new()],
        softaux_dsd_testing::Bits::LowestFirst,
    );
    header.sample_count = samples;
    let mut file = header.bytes();
    // Whole blocks of both channels.
    let audio = (samples / 8).div_ceil(4096) as usize * 4096 * 2;
    file[84..92].copy_from_slice(&(audio as u64 + 12).to_le_bytes());
    let mut state = 0x2545_f491_u32;
    file.extend((0..audio).map(|_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) as u8
    }));

    let package = read_package(Cursor::new(DSD_PACKAGE), &PackageLimits::default()).unwrap();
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
        extension: Some("dsf".into()),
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
        .open(Box::new(Cursor::new(file)), &hint, config, &[])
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
        "{}: {lasts:.1} s in {} channels converted to {} Hz in {:.0} ms: {speed:.0} times real time",
        info.format_name,
        info.channels,
        info.sample_rate,
        taken * 1000.0
    );
    speed
}

// nornheim: SOFT-115
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn dsd64_stereo_converts_at_fifty_times_real_time_or_better() {
    let speed = dsd_times_real_time(1, 30);

    assert!(speed >= 50.0, "{speed:.0} times real time");
}

// nornheim: SOFT-115
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn dsd256_stereo_converts_at_ten_times_real_time_or_better() {
    let speed = dsd_times_real_time(4, 10);

    assert!(speed >= 10.0, "{speed:.0} times real time");
}

/// What a run of the tempo and pitch plugin measured.
struct Measured {
    /// How many times faster than the audio plays it was made.
    speed: f64,
    /// The longest a single call took, as a share of the time the audio it
    /// made, or took when it made none, lasts.
    worst_call: f64,
}

/// Makes a minute of stereo at 48 kHz at this tempo and with the pitch
/// raised by this many semitones, in the blocks the player gives.
fn tempo_and_pitch(tempo: f32, semitones: f32) -> Measured {
    const SAMPLE_RATE: u32 = 48_000;
    const BLOCK: usize = 1024;
    const SECONDS: usize = 60;

    let package = read_package(Cursor::new(TEMPO_PACKAGE), &PackageLimits::default()).unwrap();
    let runtime = PluginRuntime::new(engine::new().unwrap()).unwrap();
    let component = Component::new(runtime.engine(), &package.component).unwrap();
    let mut instance = DspInstance::prepare(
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
            channels: 2,
            max_block_frames: BLOCK as u32,
            max_output_frames: BLOCK as u32,
        },
        &[ParamValue::Number(tempo), ParamValue::Number(semitones)],
        DspTimeLimits::default(),
    )
    .unwrap();
    // A chord in one channel and another in the other: every block has
    // peaks to find and phases to work out.
    let tone = |frequency: f64, frame: usize| {
        (0.2 * (std::f64::consts::TAU * frequency * frame as f64 / f64::from(SAMPLE_RATE)).sin())
            as f32
    };
    let wanted = SECONDS * SAMPLE_RATE as usize;
    let mut buffer = vec![0.0f32; 2 * BLOCK];

    // The time the calls take: making the input is not the plugin's work.
    let mut taken = 0.0f64;
    let (mut read, mut written) = (0usize, 0usize);
    let mut worst_call = 0.0f64;
    while written < wanted {
        for frame in 0..BLOCK {
            let at = read + frame;
            buffer[frame] = tone(220.0, at) + tone(277.2, at) + tone(329.6, at);
            buffer[BLOCK + frame] = tone(440.0, at) + tone(659.3, at);
        }
        let call = Instant::now();
        let processed = instance
            .process_frames(&mut buffer, BLOCK, &[], Duration::from_secs(60))
            .unwrap();
        let took = call.elapsed().as_secs_f64();
        let lasts = processed.frames_read.max(processed.frames_written).max(1) as f64
            / f64::from(SAMPLE_RATE);
        taken += took;
        worst_call = worst_call.max(took / lasts);
        read += processed.frames_read;
        written += processed.frames_written;
    }
    // What the listener hears is what comes out: that is the audio the
    // plugin has to keep ahead of.
    let lasts = written as f64 / f64::from(SAMPLE_RATE);
    let speed = lasts / taken;
    println!(
        "tempo {tempo}, pitch {semitones:+} semitones: {lasts:.1} s of stereo at 48 kHz made in {:.0} ms: {speed:.0} times real time; the slowest call took {:.0} % of the time its audio lasts",
        taken * 1000.0,
        worst_call * 100.0
    );
    Measured { speed, worst_call }
}

// nornheim: SOFT-78/AC6
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn stereo_at_a_changed_tempo_is_made_at_twenty_times_real_time_or_better() {
    let speed = tempo_and_pitch(0.8, 0.0).speed;

    assert!(speed >= 20.0, "{speed:.0} times real time");
}

// nornheim: SOFT-78/AC6
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn stereo_raised_an_octave_is_made_at_twenty_times_real_time_or_better() {
    // The most work there is to ask for: the highest pitch.
    let speed = tempo_and_pitch(1.0, 12.0).speed;

    assert!(speed >= 20.0, "{speed:.0} times real time");
}

// nornheim: SOFT-75
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn slowest_call_with_stereo_raised_an_octave_takes_a_quarter_of_the_time_its_audio_lasts_or_less() {
    let worst = tempo_and_pitch(1.0, 12.0).worst_call;

    assert!(worst <= 0.25, "{:.0} % of the time", worst * 100.0);
}

/// Decodes `seconds` of 24-bit audio at 96 kHz in two channels to its end
/// and returns how many times faster than it plays that was. The samples
/// are a pattern: they are turned into float the same way whatever they
/// are.
fn wav_times_real_time(seconds: u32) -> f64 {
    let data: Vec<u8> = (0..seconds as usize * 96_000 * 6)
        .map(|byte| (byte * 31 % 251) as u8)
        .collect();
    let file = softaux_wav_testing::File::pcm(2, 96_000, 24, data).bytes();
    let package = read_package(Cursor::new(WAV_PACKAGE), &PackageLimits::default()).unwrap();
    let runtime = PluginRuntime::new(engine::new().unwrap()).unwrap();
    let component = Component::new(runtime.engine(), &package.component).unwrap();
    let mut decoder = DecoderInstance::new(
        &runtime,
        &component,
        InstanceConfig {
            kind: PluginKind::Decoder,
            plugin: None,
            memory_ceiling: package.manifest.memory_mib.unwrap() as usize * 1024 * 1024,
            assets: Assets::none(),
        },
        DecoderLimits::default(),
        DecoderTimeLimits::default(),
    )
    .unwrap();
    let hint = SourceHint {
        extension: Some("wav".into()),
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
        .open(Box::new(Cursor::new(file)), &hint, config, &[])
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
        "WAV, 24 bits at 96 kHz in stereo: {lasts:.1} s decoded in {:.0} ms: {speed:.0} times real time",
        taken * 1000.0
    );
    speed
}

// nornheim: SOFT-138/AC2
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn wav_of_24_bits_at_96_khz_in_stereo_decodes_at_a_hundred_times_real_time_or_better() {
    let speed = wav_times_real_time(60);

    assert!(speed >= 100.0, "{speed:.0} times real time");
}
