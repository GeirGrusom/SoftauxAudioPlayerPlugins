//! The Opus plugin package, loaded and called through the player's Plugin
//! Host: what the host is given for Opus files.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use softaux_ogg::{Event, Packets};
use softaux_ogg_testing::{PageSpec, Piece};
use softaux_opus::{OpusFile, packet_frames};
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
use softaux_plugin_tests::{FLAC_PACKAGE, OPUS_PACKAGE};
use wasmtime::component::Component;

/// Half a second of two tones in stereo: 24,000 frames, 12,738 bytes.
const STEREO: &str = "stereo.opus";
/// Half a second of six tones in 5.1.
const SURROUND: &str = "surround-6.opus";
/// A fifth of a second with tags.
const TAGGED: &str = "tagged.opus";
/// Vorbis, in the same container.
const VORBIS: &str = "vorbis.ogg";

/// One of the Opus library's committed test files.
fn committed(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../opus/decoder/tests/files")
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
    decoder_of(OPUS_PACKAGE)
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

/// A decoder with a file open for playing.
fn opened(bytes: Vec<u8>) -> DecoderInstance {
    let mut decoder = decoder();
    decoder
        .open(source(bytes), &hint(Some("opus")), config(false), &[])
        .unwrap();
    decoder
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

/// The packets of an Opus file: its header, its tags, its audio.
fn packets_of(file: &[u8]) -> Vec<Vec<u8>> {
    let mut reader = Packets::new(file);
    let mut packets = Vec::new();
    while let Some(event) = reader.next_event().unwrap() {
        if let Event::Packet(packet) = event {
            packets.push(packet.data);
        }
    }
    packets
}

/// An Opus file of a header, a packet of tags, and audio packets `times`
/// over, ten to a page.
fn file_of(head: &[u8], tags: &[u8], audio: &[Vec<u8>], times: usize) -> Vec<u8> {
    const SERIAL: u32 = 0x0b05_0002;
    let mut file = PageSpec::new(SERIAL, 0, &[Piece::End(head)])
        .first()
        .bytes();
    file.extend(PageSpec::new(SERIAL, 1, &[Piece::End(tags)]).bytes());
    let audio: Vec<&Vec<u8>> = std::iter::repeat_n(audio, times).flatten().collect();
    let groups: Vec<_> = audio.chunks(10).collect();
    let mut granule = 0;
    for (index, group) in groups.iter().enumerate() {
        granule += group
            .iter()
            .map(|packet| packet_frames(packet).unwrap() as u64)
            .sum::<u64>();
        let pieces: Vec<_> = group.iter().map(|packet| Piece::End(packet)).collect();
        let page = PageSpec::new(SERIAL, 2 + index as u32, &pieces).granule(granule);
        file.extend(if index + 1 == groups.len() {
            page.last().bytes()
        } else {
            page.bytes()
        });
    }
    file
}

/// Five minutes of stereo: the packets of `stereo.opus` 600 times over.
/// 6.9 MB.
fn long_file() -> Vec<u8> {
    let packets = packets_of(&committed(STEREO));
    file_of(&packets[0], &packets[1], &packets[2..], 600)
}

/// `stereo.opus` with a title and a front cover in its tags.
fn with_a_cover() -> Vec<u8> {
    // A FLAC picture block: type 3, "image/png", no description, no sizes,
    // and thirteen bytes of image.
    let mut block = 3u32.to_be_bytes().to_vec();
    block.extend(9u32.to_be_bytes());
    block.extend(b"image/png");
    block.extend([0; 4 + 16]);
    block.extend(13u32.to_be_bytes());
    block.extend(b"the cover png");
    assert_eq!(block.len() % 3, 0, "a length base64 writes without padding");
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let picture: String = block
        .chunks(3)
        .flat_map(|group| {
            let bits = u32::from(group[0]) << 16 | u32::from(group[1]) << 8 | u32::from(group[2]);
            [18, 12, 6, 0].map(|shift| char::from(LETTERS[(bits >> shift & 63) as usize]))
        })
        .collect();

    let mut tags = b"OpusTags".to_vec();
    tags.extend(0u32.to_le_bytes());
    tags.extend(2u32.to_le_bytes());
    for comment in ["TITLE=Blue", &format!("METADATA_BLOCK_PICTURE={picture}")] {
        tags.extend((comment.len() as u32).to_le_bytes());
        tags.extend(comment.as_bytes());
    }
    let packets = packets_of(&committed(STEREO));
    file_of(&packets[0], &tags, &packets[2..], 1)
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

/// What the library decodes from `frame` to the end of the file, without
/// a host.
fn by_the_library(bytes: Vec<u8>, frame: u64) -> Vec<f32> {
    let mut file = OpusFile::open(Cursor::new(bytes), false).unwrap();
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

// nornheim: SOFT-123/AC1
#[test]
fn package_is_read_by_the_host_as_a_decoder_for_opus() {
    let manifest = package(OPUS_PACKAGE).manifest;

    assert_eq!(
        (manifest.kind, manifest.decoder.unwrap().extensions),
        (PluginKind::Decoder, vec!["opus".to_owned()])
    );
}

// nornheim: SOFT-123/AC1
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package(OPUS_PACKAGE);

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// probe

// nornheim: SOFT-123/AC1
#[test]
fn probe_of_an_opus_file_is_certain() {
    let answer = decoder()
        .probe(source(committed(STEREO)), &hint(Some("opus")))
        .unwrap();

    assert_eq!(answer, ProbeMatch::Certain);
}

// nornheim: SOFT-123/AC1
#[test]
fn probe_of_an_opus_file_named_as_ogg_is_certain() {
    let answer = decoder()
        .probe(source(committed(STEREO)), &hint(Some("ogg")))
        .unwrap();

    assert_eq!(answer, ProbeMatch::Certain);
}

// nornheim: SOFT-123/AC1
#[test]
fn probe_of_a_vorbis_file_named_as_opus_is_no() {
    let answer = decoder()
        .probe(source(committed(VORBIS)), &hint(Some("opus")))
        .unwrap();

    assert_eq!(answer, ProbeMatch::No);
}

// nornheim: SOFT-123/AC1
#[test]
fn probe_of_an_opus_file_by_the_flac_plugin_is_no() {
    let answer = decoder_of(FLAC_PACKAGE)
        .probe(source(committed(STEREO)), &hint(None))
        .unwrap();

    assert_eq!(answer, ProbeMatch::No);
}

// nornheim: SOFT-123/AC1
#[test]
fn probe_reads_4_kib_of_the_file() {
    let (source, bytes_read) = watched(long_file());

    decoder().probe(source, &hint(Some("opus"))).unwrap();

    assert_eq!(bytes_read.load(Relaxed), 4096);
}

// open

// nornheim: SOFT-123/AC1
#[test]
fn open_of_a_file_gives_its_source_information() {
    let mut decoder = decoder();

    let info = decoder
        .open(
            source(committed(STEREO)),
            &hint(Some("opus")),
            config(false),
            &[],
        )
        .unwrap();

    assert_eq!(
        info,
        SourceInfo {
            sample_rate: 48_000,
            channels: 2,
            frames: Some(24_000),
            seekable: true,
            subsongs: 1,
            format_name: "Opus".into(),
            bits_per_sample: None,
            // 12,738 bytes in half a second.
            bit_rate: Some(203_808),
            lossless: false,
        }
    );
}

// nornheim: SOFT-123/AC1
#[test]
fn open_of_a_file_in_surround_gives_its_six_channels() {
    let mut decoder = decoder();

    let info = decoder
        .open(
            source(committed(SURROUND)),
            &hint(Some("opus")),
            config(false),
            &[],
        )
        .unwrap();

    assert_eq!((info.channels, info.frames), (6, Some(24_000)));
}

// nornheim: SOFT-123/AC1, SOFT-122/AC5
#[test]
fn open_for_the_tags_only_reads_the_start_and_the_end_of_the_file() {
    let file = long_file();
    let size = file.len();
    let (source, bytes_read) = watched(file);

    decoder()
        .open(source, &hint(Some("opus")), config(true), &[])
        .unwrap();

    // Of 6.9 MB: the first four bytes, 64 KiB for the header, 128 KiB at
    // the end, and 64 KiB for the headers and the first page of audio.
    assert!(size > 6_000_000, "{size}");
    assert_eq!(bytes_read.load(Relaxed), 4 + 4 * 64 * 1024);
}

// nornheim: SOFT-123/AC1
#[test]
fn open_of_a_vorbis_file_fails_as_unsupported_saying_it_is_not_opus() {
    let error = decoder()
        .open(
            source(committed(VORBIS)),
            &hint(Some("opus")),
            config(false),
            &[],
        )
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "the decoder reported: PluginError::Unsupported(\"the file is not Opus: its first packet is not an Opus header\")"
    );
}

// metadata and pictures

// nornheim: SOFT-123/AC1
#[test]
fn metadata_gives_the_tags_of_the_file_under_the_standard_keys() {
    let mut decoder = decoder();
    decoder
        .open(
            source(committed(TAGGED)),
            &hint(Some("opus")),
            config(true),
            &[],
        )
        .unwrap();

    let tags: Vec<(String, String)> = decoder
        .metadata()
        .unwrap()
        .into_iter()
        .map(|Tag { key, value }| (key, value))
        .collect();

    let expected = [
        ("encoder", "Lavc libopus"),
        ("title", "Sång"),
        ("artist", "The Artist"),
        ("album", "The Album"),
        ("album-artist", "The Album Artist"),
        ("date", "2024-03-01"),
        ("genre", "Metal"),
        ("track-number", "3/12"),
        ("disc-number", "1/2"),
        ("comment", "A note"),
        ("replaygain-track-gain", "0.00 dB"),
        ("replaygain-album-gain", "6.00 dB"),
    ]
    .map(|(key, value)| (key.to_owned(), value.to_owned()));
    assert_eq!(tags, expected);
}

// nornheim: SOFT-123/AC1
#[test]
fn pictures_gives_the_front_cover_of_the_tags() {
    let mut decoder = decoder();
    decoder
        .open(
            source(with_a_cover()),
            &hint(Some("opus")),
            config(true),
            &[],
        )
        .unwrap();

    let pictures = decoder.pictures().unwrap();

    assert_eq!(
        pictures,
        [Picture {
            kind: PictureKind::FrontCover,
            media_type: "image/png".into(),
            data: b"the cover png".to_vec(),
        }]
    );
}

// decode

// nornheim: SOFT-123/AC1
#[test]
fn decode_gives_the_library_s_samples_channel_after_channel() {
    let mut decoder = opened(committed(STEREO));

    let blocks = decode_all(&mut decoder, 4096);

    assert_eq!(in_turn(&blocks, 2), by_the_library(committed(STEREO), 0));
}

// nornheim: SOFT-123/AC1
#[test]
fn decode_of_surround_gives_the_library_s_samples_channel_after_channel() {
    let mut decoder = opened(committed(SURROUND));

    let blocks = decode_all(&mut decoder, 4096);

    assert_eq!(in_turn(&blocks, 6), by_the_library(committed(SURROUND), 0));
}

// nornheim: SOFT-123/AC1
#[test]
fn decode_gives_as_many_frames_as_were_asked_for_until_the_last() {
    let mut decoder = opened(committed(STEREO));

    let sizes: Vec<usize> = decode_all(&mut decoder, 10_000)
        .iter()
        .map(|block| block.len() / 2)
        .collect();

    // Half a second of 24,000 frames, at most 4096 to a call.
    assert_eq!(sizes, [[4096; 5].as_slice(), &[3520]].concat());
}

// seek

// nornheim: SOFT-123/AC1
#[test]
fn seek_returns_the_frame_asked_for() {
    let mut decoder = opened(long_file());

    assert_eq!(decoder.seek(7_654_321).unwrap(), 7_654_321);
}

// nornheim: SOFT-123/AC1
#[test]
fn decode_after_a_seek_gives_the_library_s_samples_from_that_frame() {
    let mut decoder = opened(long_file());
    decoder.seek(14_390_000).unwrap();

    let blocks = decode_all(&mut decoder, 4096);

    assert_eq!(in_turn(&blocks, 2), by_the_library(long_file(), 14_390_000));
}

// nornheim: SOFT-123/AC1
#[test]
fn seek_beyond_the_end_returns_the_files_length() {
    let mut decoder = opened(committed(STEREO));

    assert_eq!(decoder.seek(1_000_000).unwrap(), 24_000);
}
