//! The MP3 plugin package, loaded and called through the player's Plugin
//! Host: what the host is given for MP3 files.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use softaux_mp3::Mp3;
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
use softaux_plugin_tests::{FLAC_PACKAGE, MP3_PACKAGE};
use wasmtime::component::Component;

/// A second of two tones at 44.1 kHz in stereo, with a variable bit rate
/// and an information frame: 7832 bytes.
const TONES: &str = "tones-44100-stereo-vbr.mp3";
/// The same at a constant bit rate without an information frame: 16,718
/// bytes.
const BARE: &str = "tones-44100-stereo-cbr-bare.mp3";

/// One of the MP3 library's committed test files.
fn committed(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../mp3/decoder/tests/files")
        .join(name);
    std::fs::read(path).unwrap()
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
    decoder_of(MP3_PACKAGE)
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

fn tagged(name: &str) -> Vec<u8> {
    let mut bytes = id3_tag();
    bytes.extend(committed(name));
    bytes
}

/// A file of an information frame that states them and 2000 MP3 frames of
/// silence at 128 kbit/s: 834,417 bytes, 52 seconds.
fn long_file() -> Vec<u8> {
    let silent = |third: u8| {
        let mut frame = vec![0xff, 0xfb, third, 0x00];
        frame.resize(417, 0);
        frame
    };
    let mut information = silent(0x90);
    information[36..48].copy_from_slice(b"Xing\0\0\0\x01\0\0\x07\xd0");
    let mut file = information;
    file.extend(silent(0x90).repeat(2000));
    file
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

/// Blocks of channel-after-channel samples as one run of samples, a value
/// for each channel in turn, which is how the library gives them.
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

/// What the library decodes from `sample` to the end of the file, without
/// a host.
fn by_the_library(bytes: Vec<u8>, sample: u64) -> Vec<f32> {
    let mut file = Mp3::open(Cursor::new(bytes), false).unwrap();
    file.seek(sample).unwrap();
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

// nornheim: SOFT-102
#[test]
fn package_is_read_by_the_host_as_a_decoder_for_mp3() {
    let manifest = package(MP3_PACKAGE).manifest;

    assert_eq!(
        (manifest.kind, manifest.decoder.unwrap().extensions),
        (PluginKind::Decoder, vec!["mp3".to_owned()])
    );
}

// nornheim: SOFT-102
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package(MP3_PACKAGE);

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// probe

// nornheim: SOFT-102
#[test]
fn probe_of_an_mp3_file_is_certain() {
    let answer = decoder()
        .probe(source(committed(TONES)), &hint(Some("mp3")))
        .unwrap();

    assert_eq!(answer, ProbeMatch::Certain);
}

// nornheim: SOFT-102
#[test]
fn probe_of_an_mp3_file_without_an_extension_is_certain() {
    let answer = decoder().probe(source(tagged(TONES)), &hint(None)).unwrap();

    assert_eq!(answer, ProbeMatch::Certain);
}

// With the two below, the host's rule gives an MP3 file to the MP3 plugin
// and a FLAC file to the FLAC plugin whatever they are named: the plugin
// that is certain is chosen.

// nornheim: SOFT-102
#[test]
fn probe_of_an_mp3_file_by_the_flac_plugin_is_no() {
    let answer = decoder_of(FLAC_PACKAGE)
        .probe(source(tagged(TONES)), &hint(None))
        .unwrap();

    assert_eq!(answer, ProbeMatch::No);
}

// nornheim: SOFT-102
#[test]
fn probe_of_a_flac_file_behind_an_id3_tag_is_no() {
    let mut bytes = id3_tag();
    bytes.extend_from_slice(b"fLaC\x80\x00\x00\x22");
    bytes.extend([0x12; 30_000]);

    let answer = decoder().probe(source(bytes), &hint(Some("mp3"))).unwrap();

    assert_eq!(answer, ProbeMatch::No);
}

// nornheim: SOFT-102
#[test]
fn probe_reads_the_start_of_a_tag_and_16_kib_of_the_audio() {
    let (source, bytes_read) = watched(long_file());

    decoder().probe(source, &hint(Some("mp3"))).unwrap();

    assert_eq!(bytes_read.load(Relaxed), 10 + 16 * 1024);
}

// open

// nornheim: SOFT-102
#[test]
fn open_of_a_file_gives_its_source_information() {
    let mut decoder = decoder();

    let info = decoder
        .open(
            source(committed(TONES)),
            &hint(Some("mp3")),
            config(false),
            &[],
        )
        .unwrap();

    assert_eq!(
        info,
        SourceInfo {
            sample_rate: 44_100,
            channels: 2,
            frames: Some(44_100),
            seekable: true,
            subsongs: 1,
            format_name: "MP3".into(),
            bits_per_sample: None,
            bit_rate: Some(59_320),
            lossless: false,
        }
    );
}

// nornheim: SOFT-102
#[test]
fn open_for_the_tags_only_reads_the_tags_at_both_ends_and_the_start_of_the_audio() {
    let tag = id3_tag().len() as u64;
    let mut bytes = id3_tag();
    bytes.extend(long_file());
    let (source, bytes_read) = watched(bytes);

    decoder()
        .open(source, &hint(Some("mp3")), config(true), &[])
        .unwrap();

    // The tag's header, the tag, 64 KiB at the end, 64 KiB of audio.
    assert_eq!(bytes_read.load(Relaxed), 10 + tag + 2 * 64 * 1024);
}

// nornheim: SOFT-102
#[test]
fn open_of_a_file_that_is_not_mpeg_audio_fails_with_bad_data() {
    let error = decoder()
        .open(
            source(vec![0x55; 100_000]),
            &hint(Some("mp3")),
            config(false),
            &[],
        )
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "the decoder reported: PluginError::BadData(\"no MP3 frame was found in the first 65536 bytes of the audio\")"
    );
}

// metadata and pictures

// nornheim: SOFT-102
#[test]
fn metadata_gives_the_tags_of_the_id3_tag() {
    let mut decoder = decoder();
    decoder
        .open(source(tagged(TONES)), &hint(Some("mp3")), config(true), &[])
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

// nornheim: SOFT-102
#[test]
fn pictures_gives_the_front_cover_of_the_id3_tag() {
    let mut decoder = decoder();
    decoder
        .open(source(tagged(TONES)), &hint(Some("mp3")), config(true), &[])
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

// decode

// nornheim: SOFT-102
#[test]
fn decode_gives_the_library_s_samples_channel_after_channel() {
    let mut decoder = decoder();
    decoder
        .open(
            source(committed(TONES)),
            &hint(Some("mp3")),
            config(false),
            &[],
        )
        .unwrap();

    let blocks = decode_all(&mut decoder, 4096);

    assert_eq!(in_turn(&blocks, 2), by_the_library(committed(TONES), 0));
}

// nornheim: SOFT-102
#[test]
fn decode_gives_as_many_frames_as_were_asked_for_until_the_last() {
    let mut decoder = decoder();
    decoder
        .open(
            source(committed(TONES)),
            &hint(Some("mp3")),
            config(false),
            &[],
        )
        .unwrap();

    let sizes: Vec<usize> = decode_all(&mut decoder, 10_000)
        .iter()
        .map(|block| block.len() / 2)
        .collect();

    // A second of 44,100 samples, at most 4096 to a call.
    assert_eq!(sizes, [[4096; 10].as_slice(), &[3140]].concat());
}

// nornheim: SOFT-102
#[test]
fn decode_of_a_file_cut_in_a_frame_gives_its_whole_frames_and_then_the_end() {
    let mut bytes = committed(BARE);
    // Ten frames and a half.
    bytes.truncate(4390);
    let mut decoder = decoder();
    decoder
        .open(source(bytes), &hint(Some("mp3")), config(false), &[])
        .unwrap();

    let frames: usize = decode_all(&mut decoder, 4096)
        .iter()
        .map(|block| block.len() / 2)
        .sum();

    assert_eq!(frames, 10 * 1152);
}

// seek

// nornheim: SOFT-102
#[test]
fn seek_returns_the_frame_asked_for() {
    let mut decoder = decoder();
    decoder
        .open(
            source(committed(TONES)),
            &hint(Some("mp3")),
            config(false),
            &[],
        )
        .unwrap();

    assert_eq!(decoder.seek(20_123).unwrap(), 20_123);
}

// nornheim: SOFT-102
#[test]
fn decode_after_a_seek_gives_the_library_s_samples_from_that_frame() {
    let mut decoder = decoder();
    decoder
        .open(
            source(committed(TONES)),
            &hint(Some("mp3")),
            config(false),
            &[],
        )
        .unwrap();
    decoder.seek(20_123).unwrap();

    let blocks = decode_all(&mut decoder, 4096);

    assert_eq!(
        in_turn(&blocks, 2),
        by_the_library(committed(TONES), 20_123)
    );
}

// nornheim: SOFT-102
#[test]
fn seek_beyond_the_end_returns_the_files_length() {
    let mut decoder = decoder();
    decoder
        .open(
            source(committed(TONES)),
            &hint(Some("mp3")),
            config(false),
            &[],
        )
        .unwrap();

    assert_eq!(decoder.seek(1_000_000).unwrap(), 44_100);
}
