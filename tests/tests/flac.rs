//! The FLAC plugin package, loaded and called through the player's Plugin
//! Host: what the host is given for FLAC files.

#[path = "../../flac/decoder/tests/support/writer.rs"]
#[allow(dead_code, reason = "the tests use part of the FLAC writer")]
mod writer;

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use softaux_plugin_host::component::check_component;
use softaux_plugin_host::decoder::{
    DecodeError, DecoderInstance, DecoderLimits, DecoderTimeLimits, OpenConfig, ParamValue,
    Picture, PictureKind, PluginError, ProbeMatch, SourceHint, SourceInfo, Tag,
};
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::io::Source;
use softaux_plugin_host::manifest::PluginKind;
use softaux_plugin_host::package::{Package, PackageLimits, read_package};
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_tests::FLAC_PACKAGE;
use wasmtime::component::Component;
use writer::{
    Frame, PICTURE, StreamInfoFields, VORBIS_COMMENT, comments_block, picture_block, samples,
    stream,
};

const BLOCK: usize = 4096;

fn package() -> Package {
    read_package(Cursor::new(FLAC_PACKAGE), &PackageLimits::default()).unwrap()
}

/// An instance of the plugin, with the memory ceiling its manifest asks for.
fn decoder() -> DecoderInstance {
    let package = package();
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

fn hint() -> SourceHint {
    SourceHint {
        extension: Some("flac".into()),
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

/// A FLAC file and the audio it holds, one vector for each channel.
struct File {
    bytes: Vec<u8>,
    channels: Vec<Vec<i64>>,
    bits: u32,
    /// Where the first frame starts.
    first_frame: u64,
}

/// A file of `frames` blocks of 4096 samples, stored as they are, with a
/// title, an artist and a front cover.
fn file(channels: u32, bits: u32, frames: usize) -> File {
    let audio: Vec<Vec<i64>> = (0..channels)
        .map(|channel| samples(u64::from(channel) + 1, frames * BLOCK, bits))
        .collect();
    let blocks: Vec<Frame> = (0..frames)
        .map(|index| {
            let block = audio
                .iter()
                .map(|channel| channel[index * BLOCK..][..BLOCK].to_vec())
                .collect();
            Frame::verbatim(index as u64, bits, block)
        })
        .collect();
    let mut info = StreamInfoFields::new(channels, bits);
    info.min_block_size = BLOCK as u16;
    info.max_block_size = BLOCK as u16;
    info.total_samples = (frames * BLOCK) as u64;
    let metadata = [
        (
            VORBIS_COMMENT,
            comments_block(&[b"TITLE=Blue", b"ALBUMARTIST=Someone", b"Mood=calm"]),
        ),
        (PICTURE, picture_block(3, "image/png", "", b"cover bytes")),
    ];
    let bytes = stream(&info, &metadata, &blocks);
    let audio_bytes: usize = blocks.iter().map(|block| block.to_bytes().len()).sum();
    File {
        first_frame: (bytes.len() - audio_bytes) as u64,
        bytes,
        channels: audio,
        bits,
    }
}

impl File {
    /// The samples as the contract gives them: floats, channel after
    /// channel, for the frames from `first` to `end`.
    fn floats(&self, first: usize, end: usize) -> Vec<f32> {
        let scale = (1u64 << (self.bits - 1)) as f32;
        self.channels
            .iter()
            .flat_map(|channel| channel[first..end].iter().map(move |&s| s as f32 / scale))
            .collect()
    }

    fn source(&self) -> Box<dyn Source> {
        Box::new(Cursor::new(self.bytes.clone()))
    }
}

/// A source that records what is read from it.
#[derive(Clone, Default)]
struct Watch {
    /// One past the furthest byte read.
    read_to: Arc<AtomicU64>,
    bytes_read: Arc<AtomicU64>,
    /// The size asked for by each read.
    reads: Arc<Mutex<Vec<usize>>>,
}

struct Watched {
    inner: Cursor<Vec<u8>>,
    watch: Watch,
}

impl Read for Watched {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        if count > 0 {
            self.watch.read_to.fetch_max(self.inner.position(), Relaxed);
        }
        self.watch.bytes_read.fetch_add(count as u64, Relaxed);
        self.watch.reads.lock().unwrap().push(buffer.len());
        Ok(count)
    }
}

impl Seek for Watched {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

fn watched(bytes: Vec<u8>) -> (Box<dyn Source>, Watch) {
    let watch = Watch::default();
    let source = Watched {
        inner: Cursor::new(bytes),
        watch: watch.clone(),
    };
    (Box::new(source), watch)
}

/// An ID3v2 tag of 300 bytes of content.
fn id3_tag() -> Vec<u8> {
    let mut tag = b"ID3\x04\x00\x00\x00\x00\x02\x2c".to_vec();
    tag.extend([0xaa; 300]);
    tag
}

/// An open decoder and what `open` returned.
fn opened(file: &File) -> (DecoderInstance, SourceInfo) {
    let mut decoder = decoder();
    let info = decoder
        .open(file.source(), &hint(), config(false), &[])
        .unwrap();
    (decoder, info)
}

/// Everything the decoder gives until the end, asking for `max_frames` at a
/// time: the blocks as they came.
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

/// Blocks of channel-after-channel samples, joined into one such block.
fn joined(blocks: &[Vec<f32>], channels: usize) -> Vec<f32> {
    (0..channels)
        .flat_map(|channel| {
            blocks.iter().flat_map(move |block| {
                let frames = block.len() / channels;
                block[channel * frames..][..frames].iter().copied()
            })
        })
        .collect()
}

// The package.

// nornheim: SOFT-45
#[test]
fn package_is_read_by_the_host_as_a_decoder_for_flac() {
    let manifest = package().manifest;

    assert_eq!(
        (manifest.kind, manifest.decoder.unwrap().extensions),
        (PluginKind::Decoder, vec!["flac".to_owned()])
    );
}

// nornheim: SOFT-45
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package();

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// probe

// nornheim: SOFT-45
#[test]
fn probe_of_a_flac_file_is_certain() {
    let answer = decoder().probe(file(2, 16, 4).source(), &hint()).unwrap();

    assert_eq!(answer, ProbeMatch::Certain);
}

// nornheim: SOFT-45
#[test]
fn probe_of_a_flac_file_behind_an_id3_tag_is_certain() {
    let mut bytes = id3_tag();
    bytes.extend(file(2, 16, 4).bytes);

    let answer = decoder()
        .probe(Box::new(Cursor::new(bytes)), &hint())
        .unwrap();

    assert_eq!(answer, ProbeMatch::Certain);
}

// nornheim: SOFT-45
#[test]
fn probe_of_another_format_named_flac_is_no() {
    let wav = b"RIFF\x24\x08\x00\x00WAVEfmt \x10\x00\x00\x00".to_vec();

    let answer = decoder()
        .probe(Box::new(Cursor::new(wav)), &hint())
        .unwrap();

    assert_eq!(answer, ProbeMatch::No);
}

// nornheim: SOFT-45
#[test]
fn probe_reads_the_four_bytes_of_the_marker() {
    let (source, watch) = watched(file(2, 16, 4).bytes);

    decoder().probe(source, &hint()).unwrap();

    assert_eq!(watch.bytes_read.load(Relaxed), 4);
}

// nornheim: SOFT-45
#[test]
fn probe_behind_an_id3_tag_reads_the_tags_header_and_the_marker() {
    let mut bytes = id3_tag();
    bytes.extend(file(2, 16, 4).bytes);
    let (source, watch) = watched(bytes);

    decoder().probe(source, &hint()).unwrap();

    assert_eq!(watch.bytes_read.load(Relaxed), 10 + 4);
}

// open

// nornheim: SOFT-45
#[test]
fn open_of_a_16_bit_stereo_file_gives_its_source_information() {
    let file = file(2, 16, 10);
    let audio_bits = (file.bytes.len() as u64 - file.first_frame) * 8;

    let (_, info) = opened(&file);

    assert_eq!(
        info,
        SourceInfo {
            sample_rate: 44_100,
            channels: 2,
            frames: Some(40_960),
            seekable: true,
            subsongs: 1,
            format_name: "FLAC".into(),
            bits_per_sample: Some(16),
            bit_rate: Some((audio_bits * 44_100 / 40_960) as u32),
            lossless: true,
        }
    );
}

// nornheim: SOFT-45
#[test]
fn open_of_a_24_bit_six_channel_file_gives_its_layout_and_bit_depth() {
    let (_, info) = opened(&file(6, 24, 4));

    assert_eq!(
        (info.channels, info.bits_per_sample, info.frames),
        (6, Some(24), Some(16_384))
    );
}

// nornheim: SOFT-45
#[test]
fn open_of_a_file_without_a_stated_length_gives_no_length_and_no_bit_rate() {
    let mut info = StreamInfoFields::new(1, 16);
    info.min_block_size = 16;
    let frame = Frame::verbatim(0, 16, vec![samples(1, 16, 16)]);
    let bytes = stream(&info, &[], &[frame]);

    let opened = decoder()
        .open(Box::new(Cursor::new(bytes)), &hint(), config(false), &[])
        .unwrap();

    assert_eq!((opened.frames, opened.bit_rate), (None, None));
}

// nornheim: SOFT-45
#[test]
fn open_of_a_file_with_an_invalid_sample_rate_is_bad_data_naming_the_field() {
    let mut info = StreamInfoFields::new(2, 16);
    info.sample_rate = 0;
    let bytes = stream(&info, &[], &[]);

    let error = decoder()
        .open(Box::new(Cursor::new(bytes)), &hint(), config(false), &[])
        .unwrap_err();

    assert_eq!(
        error,
        DecodeError::Plugin(PluginError::BadData(
            "STREAMINFO gives a sample rate of 0, which is not audio".into()
        ))
    );
}

// nornheim: SOFT-45
#[test]
fn open_of_a_file_that_is_not_flac_is_unsupported() {
    let error = decoder()
        .open(
            Box::new(Cursor::new(b"OggS\0\0\0\0\0\0\0\0".to_vec())),
            &hint(),
            config(false),
            &[],
        )
        .unwrap_err();

    assert_eq!(
        error,
        DecodeError::Plugin(PluginError::Unsupported("not a FLAC file".into()))
    );
}

// nornheim: SOFT-45
#[test]
fn open_for_tags_alone_reads_nothing_at_or_after_the_first_frame() {
    let file = file(2, 16, 10);
    let (source, watch) = watched(file.bytes.clone());

    decoder().open(source, &hint(), config(true), &[]).unwrap();

    assert_eq!(watch.read_to.load(Relaxed), file.first_frame);
}

// metadata and pictures

// nornheim: SOFT-45
#[test]
fn metadata_gives_the_files_comments_under_the_standard_keys() {
    let (mut decoder, _) = opened(&file(2, 16, 4));

    let tags = decoder.metadata().unwrap();

    let tag = |key: &str, value: &str| Tag {
        key: key.into(),
        value: value.into(),
    };
    assert_eq!(
        tags,
        [
            tag("title", "Blue"),
            tag("album-artist", "Someone"),
            tag("mood", "calm")
        ]
    );
}

// nornheim: SOFT-45
#[test]
fn pictures_gives_the_files_front_cover_as_stored() {
    let (mut decoder, _) = opened(&file(2, 16, 4));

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

// nornheim: SOFT-45
#[test]
fn decode_gives_a_block_of_the_files_samples_as_floats_channel_after_channel() {
    let file = file(2, 16, 4);
    let (mut decoder, _) = opened(&file);

    let block = decoder.decode(BLOCK as u32).unwrap();

    assert!(block == file.floats(0, BLOCK));
}

// nornheim: SOFT-45
#[test]
fn decode_asked_for_less_than_a_block_gives_that_many_frames() {
    let file = file(2, 16, 4);
    let (mut decoder, _) = opened(&file);

    let block = decoder.decode(1000).unwrap();

    assert!(block == file.floats(0, 1000));
}

// nornheim: SOFT-45
#[test]
fn decode_in_small_pieces_gives_the_whole_file_in_order() {
    let file = file(2, 16, 4);
    let (mut decoder, _) = opened(&file);

    let blocks = decode_all(&mut decoder, 1000);

    assert!(joined(&blocks, 2) == file.floats(0, 4 * BLOCK));
}

// nornheim: SOFT-45
#[test]
fn decode_of_a_24_bit_six_channel_file_gives_every_channel_its_own_samples() {
    let file = file(6, 24, 2);
    let (mut decoder, _) = opened(&file);

    let blocks = decode_all(&mut decoder, 8192);

    assert!(joined(&blocks, 6) == file.floats(0, 2 * BLOCK));
}

// nornheim: SOFT-45
#[test]
fn frames_decoded_to_the_end_number_what_open_reported() {
    let (mut decoder, info) = opened(&file(2, 16, 10));

    let frames: usize = decode_all(&mut decoder, 8192)
        .iter()
        .map(|block| block.len() / 2)
        .sum();

    assert_eq!(Some(frames as u64), info.frames);
}

// nornheim: SOFT-45
#[test]
fn audio_is_read_from_the_host_64_kibibytes_at_a_time() {
    let file = file(2, 16, 40);
    let (source, watch) = watched(file.bytes.clone());
    let mut decoder = decoder();
    decoder.open(source, &hint(), config(false), &[]).unwrap();
    watch.reads.lock().unwrap().clear();

    decode_all(&mut decoder, 8192);

    // The host asks its source for what the plugin asked of it, or for what
    // is left of the file when that is less.
    let audio = file.bytes.len() - file.first_frame as usize;
    let mut expected = vec![65_536; audio / 65_536];
    expected.push(audio % 65_536);
    assert_eq!(*watch.reads.lock().unwrap(), expected);
}

// seek

// nornheim: SOFT-45
#[test]
fn seek_returns_the_frame_asked_for() {
    let (mut decoder, _) = opened(&file(2, 16, 10));

    assert_eq!(decoder.seek(20_123).unwrap(), 20_123);
}

// nornheim: SOFT-45
#[test]
fn decode_after_a_seek_gives_the_audio_from_that_frame_on() {
    let file = file(2, 16, 10);
    let (mut decoder, _) = opened(&file);
    decoder.seek(20_123).unwrap();

    let blocks = decode_all(&mut decoder, 8192);

    assert!(joined(&blocks, 2) == file.floats(20_123, 10 * BLOCK));
}

// nornheim: SOFT-45
#[test]
fn seek_beyond_the_end_returns_the_files_length() {
    let (mut decoder, _) = opened(&file(2, 16, 10));

    assert_eq!(decoder.seek(1_000_000).unwrap(), 40_960);
}

// A damaged file.

// nornheim: SOFT-45
#[test]
fn frame_lost_to_damage_is_decoded_as_silence_with_the_audio_after_it_in_place() {
    let file = file(1, 16, 10);
    let mut bytes = file.bytes.clone();
    // A byte in the audio of the fourth frame.
    let frame_length = (bytes.len() - file.first_frame as usize) / 10;
    bytes[file.first_frame as usize + 3 * frame_length + 500] ^= 0x55;
    let mut decoder = decoder();
    decoder
        .open(Box::new(Cursor::new(bytes)), &hint(), config(false), &[])
        .unwrap();

    let blocks = decode_all(&mut decoder, 8192);

    let mut expected = file.floats(0, 10 * BLOCK);
    expected[3 * BLOCK..4 * BLOCK].fill(0.0);
    assert!(joined(&blocks, 1) == expected);
}

// nornheim: SOFT-45
#[test]
fn file_cut_inside_a_frame_is_bad_data_naming_where_the_audio_stops() {
    let file = file(1, 16, 10);
    let mut bytes = file.bytes.clone();
    bytes.truncate(bytes.len() - 100);
    let mut decoder = decoder();
    decoder
        .open(Box::new(Cursor::new(bytes)), &hint(), config(false), &[])
        .unwrap();
    let error = loop {
        if let Err(error) = decoder.decode(8192) {
            break error;
        }
    };

    assert_eq!(
        error,
        DecodeError::Plugin(PluginError::BadData(
            "no frame can be read after sample 36864: the file ends inside a frame".into()
        ))
    );
}

// Parameters.

// nornheim: SOFT-45
#[test]
fn setting_a_parameter_the_plugin_does_not_have_leaves_decoding_as_it_was() {
    let file = file(2, 16, 4);
    let (mut decoder, _) = opened(&file);

    decoder.set_param(0, ParamValue::Toggle(true)).unwrap();

    assert!(decoder.decode(BLOCK as u32).unwrap() == file.floats(0, BLOCK));
}
