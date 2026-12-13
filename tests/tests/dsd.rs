//! The DSD plugin package, loaded and called through the player's Plugin
//! Host: what the host is given for DSF files.
//!
//! The files are made here, from tones, by the DSD testing crate.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use softaux_dsd::{Dsf, Rate};
use softaux_dsd_testing::{Bits, File, modulate, sine};
use softaux_plugin_host::component::check_component;
use softaux_plugin_host::decoder::{
    DecoderInstance, DecoderLimits, DecoderTimeLimits, OpenConfig, Picture, PictureKind,
    ProbeMatch, SourceHint, SourceInfo, Tag,
};
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::io::Source;
use softaux_plugin_host::manifest::{ParamKind, PluginKind};
use softaux_plugin_host::package::{Package, PackageLimits, read_package};
use softaux_plugin_host::params::ParamValue;
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_tests::{DSD_PACKAGE, FLAC_PACKAGE};
use wasmtime::component::Component;

const DSD64: u32 = 2_822_400;

/// An ID3v2.3 tag with a title, an album artist and a front cover.
fn id3_tag() -> Vec<u8> {
    let mut body = Vec::new();
    let mut frame = |name: &[u8], data: &[u8]| {
        body.extend_from_slice(name);
        body.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(&[0, 0]);
        body.extend_from_slice(data);
    };
    frame(b"TIT2", b"\0Blue");
    frame(b"TPE2", b"\0Someone");
    frame(b"APIC", b"\0image/png\0\x03\0cover bytes");
    let mut tag = vec![b'I', b'D', b'3', 3, 0, 0, 0, 0, 0, body.len() as u8];
    tag.extend(body);
    tag
}

/// A tenth of a second of DSD64 in two channels, each with its own tone,
/// with a tag: 35,280 bytes of audio in each channel, in nine blocks.
fn tones() -> Vec<u8> {
    let samples = u64::from(DSD64) / 10;
    let mut file = File::new(
        DSD64,
        vec![
            modulate(sine(DSD64, 440.0, 0.5, samples)),
            modulate(sine(DSD64, 660.0, 0.4, samples)),
        ],
        Bits::LowestFirst,
    );
    file.tag = Some(id3_tag());
    file.bytes()
}

fn package(bytes: &[u8]) -> Package {
    read_package(Cursor::new(bytes), &PackageLimits::default()).unwrap()
}

/// An instance of the plugin in a package, with the memory ceiling its
/// manifest asks for.
fn decoder_of(bytes: &[u8]) -> DecoderInstance {
    let package = package(bytes);
    let runtime = PluginRuntime::new(engine::new().unwrap()).unwrap();
    let component = Component::new(runtime.engine(), &package.component).unwrap();
    DecoderInstance::new(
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
    .unwrap()
}

fn decoder() -> DecoderInstance {
    decoder_of(DSD_PACKAGE)
}

fn hint(extension: Option<&str>) -> SourceHint {
    SourceHint {
        extension: extension.map(str::to_owned),
        media_type: None,
    }
}

fn config(metadata_only: bool) -> OpenConfig {
    OpenConfig {
        output_sample_rate: 48_000,
        output_channels: 2,
        subsong: 0,
        metadata_only,
    }
}

fn source(bytes: Vec<u8>) -> Box<dyn Source> {
    Box::new(Cursor::new(bytes))
}

/// A source that counts the bytes read from it.
struct Watched {
    inner: Cursor<Vec<u8>>,
    bytes_read: Arc<AtomicU64>,
}

impl Read for Watched {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.bytes_read.fetch_add(count as u64, Relaxed);
        Ok(count)
    }
}

impl Seek for Watched {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

fn watched(bytes: Vec<u8>) -> (Box<dyn Source>, Arc<AtomicU64>) {
    let bytes_read = Arc::new(AtomicU64::new(0));
    let source = Watched {
        inner: Cursor::new(bytes),
        bytes_read: bytes_read.clone(),
    };
    (Box::new(source), bytes_read)
}

/// The plugin with the tones open for playing, at the rate it begins with.
fn playing() -> DecoderInstance {
    let mut decoder = decoder();
    decoder
        .open(source(tones()), &hint(Some("dsf")), config(false), &[])
        .unwrap();
    decoder
}

/// Everything the decoder gives until the end, asking for `max_frames` at
/// a time: the blocks as they came.
fn decode_all(decoder: &mut DecoderInstance, max_frames: u32) -> Vec<Vec<f32>> {
    let mut blocks = Vec::new();
    loop {
        let block = decoder.decode(max_frames).unwrap();
        if block.is_empty() {
            return blocks;
        }
        blocks.push(block);
    }
}

/// Blocks of channel-after-channel frames as one run of values, one for
/// each channel in turn, which is how the library gives them.
fn in_turn(blocks: &[Vec<f32>], channels: usize) -> Vec<f32> {
    blocks
        .iter()
        .flat_map(|block| {
            let frames = block.len() / channels;
            (0..frames).flat_map(move |frame| {
                (0..channels).map(move |channel| block[channel * frames + frame])
            })
        })
        .collect()
}

/// What the library gives from `frame` to the end of the file, without a
/// host.
fn by_the_library(bytes: Vec<u8>, frame: u64) -> Vec<f32> {
    let mut file = Dsf::open(Cursor::new(bytes), false, Rate::Twice).unwrap();
    file.seek(frame).unwrap();
    let mut audio = Vec::new();
    let mut piece = [0.0; 4096];
    loop {
        let read = file.read(&mut piece).unwrap();
        if read == 0 {
            return audio;
        }
        audio.extend_from_slice(&piece[..read]);
    }
}

// The package.

// nornheim: SOFT-115
#[test]
fn package_is_read_by_the_host_as_a_decoder_for_dsf_files_and_their_media_types() {
    let manifest = package(DSD_PACKAGE).manifest;

    let decoder = manifest.decoder.unwrap();
    assert_eq!(
        (manifest.kind, decoder.extensions, decoder.media_types),
        (
            PluginKind::Decoder,
            vec!["dsf".to_owned()],
            vec!["audio/x-dsf".to_owned(), "audio/dsf".to_owned()]
        )
    );
}

// nornheim: SOFT-115
#[test]
fn package_has_the_rate_as_its_one_parameter_beginning_at_88_2_khz() {
    let manifest = package(DSD_PACKAGE).manifest;

    let params: Vec<(String, ParamKind)> = manifest
        .params
        .into_iter()
        .map(|param| (param.id, param.kind))
        .collect();
    assert_eq!(
        params,
        [(
            "rate".to_owned(),
            ParamKind::Enum {
                choices: vec![
                    "88.2 kHz".to_owned(),
                    "176.4 kHz".to_owned(),
                    "352.8 kHz".to_owned()
                ],
                default: 0,
            }
        )]
    );
}

// nornheim: SOFT-115
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package(DSD_PACKAGE);

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// probe

// nornheim: SOFT-115
#[test]
fn probe_of_a_dsf_file_without_an_extension_is_certain() {
    let answer = decoder().probe(source(tones()), &hint(None)).unwrap();

    assert_eq!(answer, ProbeMatch::Certain);
}

// nornheim: SOFT-115
#[test]
fn probe_of_a_flac_file_named_dsf_is_no() {
    let mut bytes = b"fLaC\x80\x00\x00\x22".to_vec();
    bytes.extend([0x12; 30_000]);

    let answer = decoder().probe(source(bytes), &hint(Some("dsf"))).unwrap();

    assert_eq!(answer, ProbeMatch::No);
}

// nornheim: SOFT-115
#[test]
fn probe_of_a_dsf_file_by_the_flac_plugin_is_no() {
    let answer = decoder_of(FLAC_PACKAGE)
        .probe(source(tones()), &hint(None))
        .unwrap();

    assert_eq!(answer, ProbeMatch::No);
}

// nornheim: SOFT-115
#[test]
fn probe_reads_the_first_twelve_bytes() {
    let (source, bytes_read) = watched(tones());

    decoder().probe(source, &hint(Some("dsf"))).unwrap();

    assert_eq!(bytes_read.load(Relaxed), 12);
}

// open

// nornheim: SOFT-115
#[test]
fn open_of_a_file_gives_its_source_information() {
    let mut decoder = decoder();

    let info = decoder
        .open(source(tones()), &hint(Some("dsf")), config(false), &[])
        .unwrap();

    assert_eq!(
        info,
        SourceInfo {
            sample_rate: 88_200,
            channels: 2,
            frames: Some(8820),
            seekable: true,
            subsongs: 1,
            format_name: "DSD64".into(),
            bits_per_sample: Some(1),
            bit_rate: Some(5_644_800),
            lossless: true,
        }
    );
}

// nornheim: SOFT-115
#[test]
fn open_with_the_rate_set_to_176_4_khz_gives_that_rate_and_twice_the_frames() {
    let mut decoder = decoder();

    let info = decoder
        .open(
            source(tones()),
            &hint(Some("dsf")),
            config(false),
            &[ParamValue::Choice(1)],
        )
        .unwrap();

    assert_eq!((info.sample_rate, info.frames), (176_400, Some(17_640)));
}

// nornheim: SOFT-115
#[test]
fn open_with_the_rate_set_to_352_8_khz_gives_that_rate_and_four_times_the_frames() {
    let mut decoder = decoder();

    let info = decoder
        .open(
            source(tones()),
            &hint(Some("dsf")),
            config(false),
            &[ParamValue::Choice(2)],
        )
        .unwrap();

    assert_eq!((info.sample_rate, info.frames), (352_800, Some(35_280)));
}

// nornheim: SOFT-115
#[test]
fn open_for_the_tags_only_reads_what_is_before_the_audio_and_the_tag() {
    let (source, bytes_read) = watched(tones());

    decoder()
        .open(source, &hint(Some("dsf")), config(true), &[])
        .unwrap();

    assert_eq!(bytes_read.load(Relaxed), 92 + id3_tag().len() as u64);
}

// nornheim: SOFT-115
#[test]
fn open_of_a_file_the_library_refuses_fails_with_bad_data_and_the_library_s_reason() {
    let mut bytes = tones();
    // The header's sample count, made larger than the file holds.
    bytes[64..72].copy_from_slice(&10_000_000_u64.to_le_bytes());

    let error = decoder()
        .open(source(bytes), &hint(Some("dsf")), config(false), &[])
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "the decoder reported: PluginError::BadData(\"the file holds 73728 bytes of audio, and its 10000000 samples in 2 channels need 2503376\")"
    );
}

// nornheim: SOFT-115
#[test]
fn open_of_a_file_at_a_rate_the_library_does_not_play_fails_with_unsupported() {
    let mut bytes = tones();
    // The header's sampling frequency.
    bytes[56..60].copy_from_slice(&3_072_000_u32.to_le_bytes());

    let error = decoder()
        .open(source(bytes), &hint(Some("dsf")), config(false), &[])
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "the decoder reported: PluginError::Unsupported(\"DSD at 3072000 bits a second; this decoder plays 64, 128, 256 and 512 times 44100\")"
    );
}

// metadata and pictures

// nornheim: SOFT-115
#[test]
fn metadata_gives_the_tags_of_the_id3_tag_at_the_end_of_the_file() {
    let mut decoder = decoder();
    decoder
        .open(source(tones()), &hint(Some("dsf")), config(true), &[])
        .unwrap();

    let tags = decoder.metadata().unwrap();

    assert_eq!(
        tags,
        [
            Tag {
                key: "title".into(),
                value: "Blue".into()
            },
            Tag {
                key: "album-artist".into(),
                value: "Someone".into()
            },
        ]
    );
}

// nornheim: SOFT-115
#[test]
fn pictures_gives_the_front_cover_of_the_id3_tag() {
    let mut decoder = decoder();
    decoder
        .open(source(tones()), &hint(Some("dsf")), config(true), &[])
        .unwrap();

    let pictures = decoder.pictures().unwrap();

    assert_eq!(
        pictures,
        [Picture {
            kind: PictureKind::FrontCover,
            media_type: "image/png".into(),
            data: b"cover bytes".to_vec(),
        }]
    );
}

// decode and seek

// nornheim: SOFT-115
#[test]
fn decode_gives_the_library_s_frames_channel_after_channel() {
    let mut decoder = playing();

    let blocks = decode_all(&mut decoder, 1000);

    assert_eq!(in_turn(&blocks, 2), by_the_library(tones(), 0));
}

// nornheim: SOFT-115
#[test]
fn decode_after_a_seek_gives_the_library_s_frames_from_that_frame() {
    let mut decoder = playing();

    decoder.seek(5000).unwrap();
    let blocks = decode_all(&mut decoder, 1000);

    assert_eq!(in_turn(&blocks, 2), by_the_library(tones(), 5000));
}

// nornheim: SOFT-115
#[test]
fn seek_returns_the_frame_asked_for() {
    let mut decoder = playing();

    assert_eq!(decoder.seek(5000).unwrap(), 5000);
}

// nornheim: SOFT-115
#[test]
fn seek_beyond_the_end_returns_the_files_length() {
    let mut decoder = playing();

    assert_eq!(decoder.seek(1_000_000).unwrap(), 8820);
}
