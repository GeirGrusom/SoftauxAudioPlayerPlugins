//! Everything before the first frame: the marker, the stream information,
//! the seek table, comments and pictures.

mod support;

use std::io::{Cursor, Read, Seek, SeekFrom};

use softaux_flac::{Picture, SeekPoint, Tag, is_flac, read_metadata, standard_key};
use support::writer::{
    APPLICATION, CUESHEET, Frame, PADDING, PICTURE, SEEKTABLE, STREAMINFO, StreamInfoFields,
    VORBIS_COMMENT, comments_block, metadata_block, picture_block, samples, seek_table_block,
    stream,
};

fn one_frame() -> Vec<Frame> {
    vec![Frame::verbatim(0, 16, vec![samples(1, 16, 16)])]
}

fn stream_with(blocks: &[(u8, Vec<u8>)]) -> Vec<u8> {
    stream(&StreamInfoFields::new(1, 16), blocks, &one_frame())
}

fn metadata_of(stream: Vec<u8>) -> softaux_flac::Metadata {
    read_metadata(&mut Cursor::new(stream)).expect("the metadata reads")
}

fn error_of(stream: Vec<u8>) -> String {
    match read_metadata(&mut Cursor::new(stream)) {
        Ok(_) => panic!("the metadata was read"),
        Err(error) => error.to_string(),
    }
}

/// An ID3v2 tag of `length` bytes of content.
fn id3_tag(length: usize) -> Vec<u8> {
    let mut tag = b"ID3\x04\x00\x00".to_vec();
    tag.extend([
        (length >> 21) as u8 & 0x7f,
        (length >> 14) as u8 & 0x7f,
        (length >> 7) as u8 & 0x7f,
        length as u8 & 0x7f,
    ]);
    tag.extend(std::iter::repeat_n(0xaa, length));
    tag
}

/// A source that records the furthest byte read from it.
struct Watched {
    inner: Cursor<Vec<u8>>,
    /// One past the last byte that has been read.
    read_to: u64,
}

impl Read for Watched {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        if count > 0 {
            self.read_to = self.read_to.max(self.inner.position());
        }
        Ok(count)
    }
}

impl Seek for Watched {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

// The marker.

// nornheim: SOFT-40
#[test]
fn stream_starting_with_the_marker_is_flac() {
    let mut source = Cursor::new(stream_with(&[]));

    assert!(is_flac(&mut source).unwrap());
}

// nornheim: SOFT-40
#[test]
fn stream_with_the_marker_after_an_id3_tag_is_flac() {
    let mut bytes = id3_tag(300);
    bytes.extend(stream_with(&[]));

    assert!(is_flac(&mut Cursor::new(bytes)).unwrap());
}

// nornheim: SOFT-40
#[test]
fn file_of_another_format_is_reported_as_not_flac() {
    let mut source = Cursor::new(b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec());

    assert!(!is_flac(&mut source).unwrap());
}

// nornheim: SOFT-40
#[test]
fn file_shorter_than_the_marker_is_reported_as_not_flac() {
    assert!(!is_flac(&mut Cursor::new(b"fL".to_vec())).unwrap());
}

// nornheim: SOFT-40
#[test]
fn checking_for_the_marker_reads_four_bytes() {
    let mut source = Watched {
        inner: Cursor::new(stream_with(&[])),
        read_to: 0,
    };

    is_flac(&mut source).unwrap();

    assert_eq!(source.read_to, 4);
}

// nornheim: SOFT-40
#[test]
fn checking_for_the_marker_after_an_id3_tag_reads_the_tag_header_and_the_marker() {
    let mut bytes = id3_tag(300);
    bytes.extend(stream_with(&[]));
    let mut source = Watched {
        inner: Cursor::new(bytes),
        read_to: 0,
    };

    is_flac(&mut source).unwrap();

    assert_eq!(source.read_to, 10 + 300 + 4);
}

// nornheim: SOFT-40
#[test]
fn metadata_of_a_file_without_the_marker_is_refused_as_not_flac() {
    assert_eq!(
        error_of(b"OggS\0\0\0\0\0\0\0\0".to_vec()),
        "not a FLAC stream"
    );
}

// nornheim: SOFT-40
#[test]
fn metadata_after_an_id3_tag_is_read_from_behind_the_tag() {
    let mut bytes = id3_tag(300);
    bytes.extend(stream_with(&[]));

    // The tag, the marker, and the stream information with its header.
    assert_eq!(metadata_of(bytes).first_frame, 310 + 4 + 38);
}

// The stream information.

// nornheim: SOFT-40
#[test]
fn stream_information_gives_the_fields_as_stored() {
    let fields = StreamInfoFields {
        min_block_size: 1024,
        max_block_size: 4096,
        min_frame_size: 14,
        max_frame_size: 0x01_2345,
        sample_rate: 96_000,
        channels: 6,
        bits_per_sample: 24,
        total_samples: 0xf_0000_0001,
        md5: *b"0123456789abcdef",
    };

    let info = metadata_of(stream(&fields, &[], &[])).stream_info;

    assert_eq!(
        info,
        softaux_flac::StreamInfo {
            min_block_size: 1024,
            max_block_size: 4096,
            min_frame_size: 14,
            max_frame_size: 0x01_2345,
            sample_rate: 96_000,
            channels: 6,
            bits_per_sample: 24,
            total_samples: Some(0xf_0000_0001),
            md5: *b"0123456789abcdef",
        }
    );
}

// nornheim: SOFT-40
#[test]
fn stream_information_with_a_length_of_zero_gives_no_length() {
    let info = metadata_of(stream_with(&[])).stream_info;

    assert_eq!(info.total_samples, None);
}

// nornheim: SOFT-40
#[test]
fn stream_whose_first_block_is_not_stream_information_is_refused_naming_the_block() {
    let mut bytes = b"fLaC".to_vec();
    bytes.extend(metadata_block(false, PADDING, &[0; 8], None));
    bytes.extend(metadata_block(
        true,
        STREAMINFO,
        &StreamInfoFields::new(1, 16).to_bytes(),
        None,
    ));

    assert_eq!(
        error_of(bytes),
        "the first metadata block is PADDING, not STREAMINFO"
    );
}

// nornheim: SOFT-40
#[test]
fn stream_information_with_a_sample_rate_of_zero_is_refused_naming_the_field() {
    let mut fields = StreamInfoFields::new(1, 16);
    fields.sample_rate = 0;

    assert_eq!(
        error_of(stream(&fields, &[], &[])),
        "STREAMINFO gives a sample rate of 0, which is not audio"
    );
}

// nornheim: SOFT-40
#[test]
fn stream_information_with_a_block_size_below_16_is_refused_naming_the_field() {
    let mut fields = StreamInfoFields::new(1, 16);
    fields.min_block_size = 8;

    assert_eq!(
        error_of(stream(&fields, &[], &[])),
        "STREAMINFO gives a minimum block size of 8, which is below 16"
    );
}

// nornheim: SOFT-40
#[test]
fn stream_information_with_a_maximum_below_its_minimum_is_refused_naming_the_field() {
    let mut fields = StreamInfoFields::new(1, 16);
    fields.min_block_size = 4096;
    fields.max_block_size = 1024;

    assert_eq!(
        error_of(stream(&fields, &[], &[])),
        "STREAMINFO gives a maximum block size of 1024, which is below the minimum block size"
    );
}

// nornheim: SOFT-40
#[test]
fn stream_information_with_a_bit_depth_below_4_is_refused_naming_the_field() {
    let fields = StreamInfoFields::new(1, 3);

    assert_eq!(
        error_of(stream(&fields, &[], &[])),
        "STREAMINFO gives a bit depth of 3, which is below 4"
    );
}

// nornheim: SOFT-40
#[test]
fn stream_information_of_the_wrong_length_is_refused_naming_both_lengths() {
    let mut bytes = b"fLaC".to_vec();
    bytes.extend(metadata_block(true, STREAMINFO, &[0; 20], None));

    assert_eq!(error_of(bytes), "STREAMINFO is 20 bytes, not 34");
}

// The seek table.

// nornheim: SOFT-40
#[test]
fn seek_table_gives_its_points_in_order_without_placeholders() {
    let table = seek_table_block(&[
        (0, 0, 4096),
        (44_100, 60_000, 4096),
        (u64::MAX, 0, 0),
        (88_200, 125_000, 1024),
    ]);

    let metadata = metadata_of(stream_with(&[(SEEKTABLE, table)]));

    assert_eq!(
        metadata.seek_table,
        [
            SeekPoint {
                sample: 0,
                offset: 0,
                samples: 4096
            },
            SeekPoint {
                sample: 44_100,
                offset: 60_000,
                samples: 4096
            },
            SeekPoint {
                sample: 88_200,
                offset: 125_000,
                samples: 1024
            },
        ]
    );
}

// Comments.

fn tag(key: &str, value: &str) -> Tag {
    Tag {
        key: key.into(),
        value: value.into(),
    }
}

// nornheim: SOFT-40
#[test]
fn comments_are_given_as_field_and_value_in_file_order() {
    let block = comments_block(&[b"TITLE=Blue", b"ARTIST=Someone", b"Custom Field=x=y"]);

    let metadata = metadata_of(stream_with(&[(VORBIS_COMMENT, block)]));

    assert_eq!(
        metadata.comments,
        [
            ("TITLE".to_owned(), "Blue".to_owned()),
            ("ARTIST".to_owned(), "Someone".to_owned()),
            ("Custom Field".to_owned(), "x=y".to_owned()),
        ]
    );
}

// nornheim: SOFT-40
#[test]
fn field_that_occurs_twice_gives_a_tag_for_each_occurrence() {
    let block = comments_block(&[b"ARTIST=One", b"ARTIST=Two"]);

    let metadata = metadata_of(stream_with(&[(VORBIS_COMMENT, block)]));

    assert_eq!(
        metadata.tags(),
        [tag("artist", "One"), tag("artist", "Two")]
    );
}

// nornheim: SOFT-40
#[test]
fn comment_without_an_equals_sign_is_left_out() {
    let block = comments_block(&[b"TITLE=Blue", b"no separator", b"ALBUM=Sky"]);

    let metadata = metadata_of(stream_with(&[(VORBIS_COMMENT, block)]));

    assert_eq!(metadata.tags(), [tag("title", "Blue"), tag("album", "Sky")]);
}

// nornheim: SOFT-40
#[test]
fn comment_that_is_not_utf8_is_left_out() {
    let block = comments_block(&[b"TITLE=Blue", b"ARTIST=\xff\xfe", b"ALBUM=Sky"]);

    let metadata = metadata_of(stream_with(&[(VORBIS_COMMENT, block)]));

    assert_eq!(metadata.tags(), [tag("title", "Blue"), tag("album", "Sky")]);
}

// nornheim: SOFT-40
#[test]
fn comment_block_that_states_more_comments_than_it_holds_gives_those_it_holds() {
    let mut block = comments_block(&[b"TITLE=Blue"]);
    let count_at = block.len() - (4 + b"TITLE=Blue".len()) - 4;
    block[count_at..count_at + 4].copy_from_slice(&10u32.to_le_bytes());

    let metadata = metadata_of(stream_with(&[(VORBIS_COMMENT, block)]));

    assert_eq!(metadata.tags(), [tag("title", "Blue")]);
}

// nornheim: SOFT-40
#[test]
fn field_names_map_to_the_standard_keys_whatever_their_case() {
    let fields = [
        "TITLE",
        "Artist",
        "album",
        "ALBUMARTIST",
        "Album Artist",
        "TRACKNUMBER",
        "DISCNUMBER",
        "DATE",
        "GENRE",
        "COMMENT",
        "DESCRIPTION",
        "REPLAYGAIN_TRACK_GAIN",
        "REPLAYGAIN_TRACK_PEAK",
        "REPLAYGAIN_ALBUM_GAIN",
        "replaygain_album_peak",
    ];

    let keys: Vec<String> = fields.iter().map(|field| standard_key(field)).collect();

    assert_eq!(
        keys,
        [
            "title",
            "artist",
            "album",
            "album-artist",
            "album-artist",
            "track-number",
            "disc-number",
            "date",
            "genre",
            "comment",
            "comment",
            "replaygain-track-gain",
            "replaygain-track-peak",
            "replaygain-album-gain",
            "replaygain-album-peak",
        ]
    );
}

// nornheim: SOFT-40
#[test]
fn field_name_without_a_standard_key_is_passed_through_in_lowercase() {
    assert_eq!(standard_key("MusicBrainz_TrackId"), "musicbrainz_trackid");
}

// Pictures.

// nornheim: SOFT-40
#[test]
fn picture_block_gives_its_type_media_type_description_and_image_bytes() {
    let block = picture_block(3, "image/png", "the cover", b"\x89PNG image bytes");

    let metadata = metadata_of(stream_with(&[(PICTURE, block)]));

    assert_eq!(
        metadata.pictures,
        [Picture {
            picture_type: 3,
            media_type: "image/png".into(),
            description: "the cover".into(),
            data: b"\x89PNG image bytes".to_vec(),
        }]
    );
}

// nornheim: SOFT-40
#[test]
fn several_picture_blocks_give_their_pictures_in_file_order() {
    let blocks = [
        (PICTURE, picture_block(4, "image/jpeg", "", b"back")),
        (PICTURE, picture_block(3, "image/jpeg", "", b"front")),
    ];

    let types: Vec<u32> = metadata_of(stream_with(&blocks))
        .pictures
        .iter()
        .map(|picture| picture.picture_type)
        .collect();

    assert_eq!(types, [4, 3]);
}

// nornheim: SOFT-40
#[test]
fn picture_block_that_holds_a_link_is_left_out() {
    let blocks = [
        (
            PICTURE,
            picture_block(3, "-->", "", b"http://example.org/a.png"),
        ),
        (PICTURE, picture_block(4, "image/png", "", b"back")),
    ];

    let types: Vec<u32> = metadata_of(stream_with(&blocks))
        .pictures
        .iter()
        .map(|picture| picture.picture_type)
        .collect();

    assert_eq!(types, [4]);
}

// nornheim: SOFT-40
#[test]
fn picture_block_that_states_more_image_bytes_than_it_holds_is_left_out() {
    let mut cut = picture_block(3, "image/png", "", b"0123456789");
    cut.truncate(cut.len() - 4);
    let blocks = [
        (PICTURE, cut),
        (PICTURE, picture_block(4, "image/png", "", b"back")),
    ];

    let types: Vec<u32> = metadata_of(stream_with(&blocks))
        .pictures
        .iter()
        .map(|picture| picture.picture_type)
        .collect();

    assert_eq!(types, [4]);
}

// Blocks that are skipped, and where the audio starts.

// nornheim: SOFT-40
#[test]
fn first_frame_follows_the_last_block_when_other_blocks_are_skipped() {
    let blocks = [
        (PADDING, vec![0; 100]),
        (APPLICATION, b"testdata".to_vec()),
        (CUESHEET, vec![0; 50]),
        (42, vec![1; 7]),
    ];

    // The marker, then each block with a four-byte header.
    assert_eq!(
        metadata_of(stream_with(&blocks)).first_frame,
        4 + 38 + 104 + 12 + 54 + 11
    );
}

// nornheim: SOFT-40
#[test]
fn metadata_gives_the_size_of_the_source() {
    let bytes = stream_with(&[]);
    let size = bytes.len() as u64;

    assert_eq!(metadata_of(bytes).size, size);
}

// nornheim: SOFT-40
#[test]
fn block_that_declares_more_bytes_than_the_file_has_left_is_refused_naming_the_block() {
    let mut bytes = b"fLaC".to_vec();
    bytes.extend(metadata_block(
        false,
        STREAMINFO,
        &StreamInfoFields::new(1, 16).to_bytes(),
        None,
    ));
    bytes.extend(metadata_block(true, PICTURE, &[0; 10], Some(5000)));

    assert_eq!(
        error_of(bytes),
        "the PICTURE block declares 5000 bytes, and the file has 10 left"
    );
}

// nornheim: SOFT-40
#[test]
fn file_that_ends_inside_a_block_header_is_refused_as_cut_short() {
    let mut bytes = b"fLaC".to_vec();
    bytes.extend(metadata_block(
        false,
        STREAMINFO,
        &StreamInfoFields::new(1, 16).to_bytes(),
        None,
    ));
    bytes.extend([PADDING, 0]);

    assert_eq!(error_of(bytes), "the file ends inside the metadata");
}

// nornheim: SOFT-40
#[test]
fn reading_the_metadata_reads_up_to_the_first_frame_and_no_further() {
    let blocks = [
        (VORBIS_COMMENT, comments_block(&[b"TITLE=Blue"])),
        (PICTURE, picture_block(3, "image/png", "", &[7; 2000])),
        (PADDING, vec![0; 500]),
    ];
    let mut source = Watched {
        inner: Cursor::new(stream_with(&blocks)),
        read_to: 0,
    };

    let metadata = read_metadata(&mut source).unwrap();

    // The last block is padding, which is skipped without being read, so
    // the furthest byte read is its header's last.
    assert_eq!(source.read_to, metadata.first_frame - 500);
}

// nornheim: SOFT-40
#[test]
fn reading_the_metadata_leaves_the_source_at_the_first_frame() {
    let mut source = Cursor::new(stream_with(&[(PADDING, vec![0; 64])]));

    let metadata = read_metadata(&mut source).unwrap();

    assert_eq!(source.position(), metadata.first_frame);
}
