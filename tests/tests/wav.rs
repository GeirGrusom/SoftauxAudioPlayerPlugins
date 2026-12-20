//! The WAV plugin package, loaded and called through the player's Plugin
//! Host: what the host is given for WAV files.
//!
//! The files are made here, from tones, by the WAV testing crate.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use softaux_plugin_host::component::check_component;
use softaux_plugin_host::decoder::{
    DecoderInstance, DecoderLimits, DecoderTimeLimits, OpenConfig, Picture, PictureKind,
    ProbeMatch, SourceHint, SourceInfo, Tag,
};
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::io::Source;
use softaux_plugin_host::manifest::PluginKind;
use softaux_plugin_host::package::{Package, PackageLimits, read_package};
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_tests::{FLAC_PACKAGE, WAV_PACKAGE};
use softaux_wav::Wav;
use softaux_wav_testing::{File, id3_tag, in_turn as stored_in_turn, info, sine, whole};
use wasmtime::component::Component;

/// The tag chunks of the file the tests play.
fn listed() -> Vec<u8> {
    info(&[(b"INAM", b"Blue"), (b"ICMT", b"From the tape")])
}

fn tag_chunk() -> Vec<u8> {
    id3_tag(&[(b"TPE2", "Someone")], Some(("image/png", b"cover bytes")))
}

/// A fifth of a second of 24-bit audio at 48 kHz in two channels, each
/// with its own tone, with tags after the audio: 9600 frames.
fn tones() -> Vec<u8> {
    let stored = stored_in_turn(&[
        sine(48_000, 440.0, 0.5, 24, 9600),
        sine(48_000, 660.0, 0.4, 24, 9600),
    ]);
    let mut file = File::pcm(2, 48_000, 24, whole(&stored, 3));
    file.after.push((*b"LIST", listed()));
    file.after.push((*b"id3 ", tag_chunk()));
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
    decoder_of(WAV_PACKAGE)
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

/// The plugin with the tones open for playing.
fn playing() -> DecoderInstance {
    let mut decoder = decoder();
    decoder
        .open(source(tones()), &hint(Some("wav")), config(false), &[])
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
    let mut file = Wav::open(Cursor::new(bytes), false).unwrap();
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

// nornheim: SOFT-138
#[test]
fn package_is_read_by_the_host_as_a_decoder_for_wav_files_and_their_media_types() {
    let manifest = package(WAV_PACKAGE).manifest;

    let decoder = manifest.decoder.unwrap();
    assert_eq!(
        (manifest.kind, decoder.extensions, decoder.media_types),
        (
            PluginKind::Decoder,
            vec!["wav".to_owned(), "wave".to_owned()],
            vec![
                "audio/wav".to_owned(),
                "audio/x-wav".to_owned(),
                "audio/vnd.wave".to_owned()
            ]
        )
    );
}

// nornheim: SOFT-138
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package(WAV_PACKAGE);

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// probe

// nornheim: SOFT-138/AC1
#[test]
fn probe_of_a_wav_file_without_an_extension_is_certain() {
    let answer = decoder().probe(source(tones()), &hint(None)).unwrap();

    assert_eq!(answer, ProbeMatch::Certain);
}

// nornheim: SOFT-138/AC1
#[test]
fn probe_of_a_flac_file_named_wav_is_no() {
    let mut bytes = b"fLaC\x80\x00\x00\x22".to_vec();
    bytes.extend([0x12; 30_000]);

    let answer = decoder().probe(source(bytes), &hint(Some("wav"))).unwrap();

    assert_eq!(answer, ProbeMatch::No);
}

// nornheim: SOFT-138/AC1
#[test]
fn probe_of_a_wav_file_by_the_flac_plugin_is_no() {
    let answer = decoder_of(FLAC_PACKAGE)
        .probe(source(tones()), &hint(None))
        .unwrap();

    assert_eq!(answer, ProbeMatch::No);
}

// nornheim: SOFT-138/AC1
#[test]
fn probe_reads_the_first_twelve_bytes() {
    let (source, bytes_read) = watched(tones());

    decoder().probe(source, &hint(Some("wav"))).unwrap();

    assert_eq!(bytes_read.load(Relaxed), 12);
}

// open

// nornheim: SOFT-138/AC1
#[test]
fn open_of_a_file_gives_its_source_information() {
    let mut decoder = decoder();

    let info = decoder
        .open(source(tones()), &hint(Some("wav")), config(false), &[])
        .unwrap();

    assert_eq!(
        info,
        SourceInfo {
            sample_rate: 48_000,
            channels: 2,
            frames: Some(9600),
            seekable: true,
            subsongs: 1,
            format_name: "WAV".into(),
            bits_per_sample: Some(24),
            bit_rate: Some(2_304_000),
            lossless: true,
        }
    );
}

// nornheim: SOFT-138/AC3
#[test]
fn open_for_the_tags_only_reads_the_chunk_headers_the_format_and_the_tag_chunks() {
    let (source, bytes_read) = watched(tones());

    decoder()
        .open(source, &hint(Some("wav")), config(true), &[])
        .unwrap();

    // The start of the file, the headers of four chunks, the format, and
    // what the two tag chunks hold.
    let expected = 12 + 4 * 8 + 16 + listed().len() + tag_chunk().len();
    assert_eq!(bytes_read.load(Relaxed), expected as u64);
}

// nornheim: SOFT-138/AC1
#[test]
fn open_of_a_file_the_library_refuses_fails_with_bad_data_and_the_library_s_reason() {
    let mut bytes = tones();
    // The format's channel count.
    bytes[22..24].copy_from_slice(&0_u16.to_le_bytes());

    let error = decoder()
        .open(source(bytes), &hint(Some("wav")), config(false), &[])
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "the decoder reported: PluginError::BadData(\"the file says it has no channels\")"
    );
}

// nornheim: SOFT-138/AC1
#[test]
fn open_of_a_file_holding_compressed_audio_fails_with_unsupported_naming_the_format() {
    let mut bytes = tones();
    // The format's number: MP3.
    bytes[20..22].copy_from_slice(&0x55_u16.to_le_bytes());

    let error = decoder()
        .open(source(bytes), &hint(Some("wav")), config(false), &[])
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "the decoder reported: PluginError::Unsupported(\"the file holds MP3, and only uncompressed audio is played\")"
    );
}

// metadata and pictures

// nornheim: SOFT-138/AC3
#[test]
fn metadata_gives_the_tags_of_the_id3_chunk_and_then_of_the_info_list() {
    let mut decoder = decoder();
    decoder
        .open(source(tones()), &hint(Some("wav")), config(true), &[])
        .unwrap();

    let tags = decoder.metadata().unwrap();

    assert_eq!(
        tags,
        [
            Tag {
                key: "album-artist".into(),
                value: "Someone".into()
            },
            Tag {
                key: "title".into(),
                value: "Blue".into()
            },
            Tag {
                key: "comment".into(),
                value: "From the tape".into()
            },
        ]
    );
}

// nornheim: SOFT-138/AC3
#[test]
fn pictures_gives_the_front_cover_of_the_id3_chunk() {
    let mut decoder = decoder();
    decoder
        .open(source(tones()), &hint(Some("wav")), config(true), &[])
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

// nornheim: SOFT-138/AC1
#[test]
fn decode_gives_the_library_s_frames_channel_after_channel() {
    let mut decoder = playing();

    let blocks = decode_all(&mut decoder, 1000);

    assert_eq!(in_turn(&blocks, 2), by_the_library(tones(), 0));
}

// nornheim: SOFT-138/AC1
#[test]
fn decode_asked_for_more_frames_than_the_file_holds_gives_them_all_in_blocks() {
    let mut decoder = playing();

    let blocks = decode_all(&mut decoder, 1_000_000);

    assert_eq!(in_turn(&blocks, 2), by_the_library(tones(), 0));
}

// nornheim: SOFT-138/AC1
#[test]
fn decode_after_a_seek_gives_the_library_s_frames_from_that_frame() {
    let mut decoder = playing();

    decoder.seek(5000).unwrap();
    let blocks = decode_all(&mut decoder, 1000);

    assert_eq!(in_turn(&blocks, 2), by_the_library(tones(), 5000));
}

// nornheim: SOFT-138/AC1
#[test]
fn seek_returns_the_frame_asked_for() {
    let mut decoder = playing();

    assert_eq!(decoder.seek(5000).unwrap(), 5000);
}

// nornheim: SOFT-138/AC1
#[test]
fn seek_beyond_the_end_returns_the_files_length() {
    let mut decoder = playing();

    assert_eq!(decoder.seek(1_000_000).unwrap(), 9600);
}
