//! The tags and pictures of an Opus file.

mod support;

use std::io::Cursor;

use softaux_opus::{OpusFile, Picture, Tag};
use support::files::{base64, file, frames_in, open, pages, parts, picture_block, with_tags};

fn tag(key: &str, value: &str) -> Tag {
    Tag {
        key: key.into(),
        value: value.into(),
    }
}

/// The values of the tags with one of these keys, in the file's order.
fn tags_named<'a>(tags: &'a [Tag], keys: &[&str]) -> Vec<(&'a str, &'a str)> {
    tags.iter()
        .filter(|tag| keys.contains(&tag.key.as_str()))
        .map(|tag| (tag.key.as_str(), tag.value.as_str()))
        .collect()
}

// nornheim: SOFT-122/AC1
#[test]
fn tags_written_by_ffmpeg_are_given_under_the_standard_keys() {
    let bytes = file("tagged.opus");
    let opus = open(&bytes);

    assert_eq!(
        tags_named(
            opus.tags(),
            &[
                "title",
                "artist",
                "album",
                "album-artist",
                "date",
                "genre",
                "track-number",
                "disc-number",
                "comment",
            ]
        ),
        [
            ("title", "Sång"),
            ("artist", "The Artist"),
            ("album", "The Album"),
            ("album-artist", "The Album Artist"),
            ("date", "2024-03-01"),
            ("genre", "Metal"),
            ("track-number", "3/12"),
            ("disc-number", "1/2"),
            ("comment", "A note"),
        ]
    );
}

// nornheim: SOFT-122/AC1
#[test]
fn field_without_a_standard_key_is_given_under_its_own_name_in_lowercase() {
    let bytes = with_tags(&["MusicBrainz_TrackId=abc-123"]);

    assert_eq!(open(&bytes).tags(), [tag("musicbrainz_trackid", "abc-123")]);
}

// nornheim: SOFT-122/AC1
#[test]
fn file_whose_page_of_tags_is_lost_has_no_tags() {
    let parts = parts(&file("tagged.opus"));
    let mut pages = pages(&parts, 10, frames_in(&parts.audio));
    pages.remove(1);

    assert_eq!(open(&pages.concat()).tags(), []);
}

/// A picture as a comment.
fn picture_comment(picture_type: u32, media_type: &str, data: &[u8]) -> String {
    let block = picture_block(picture_type, media_type, "what it shows", data);
    format!("METADATA_BLOCK_PICTURE={}", base64(&block))
}

// nornheim: SOFT-122/AC2
#[test]
fn picture_in_the_tags_is_given_with_its_kind_and_media_type() {
    let image: Vec<u8> = (0..=255).collect();
    let bytes = with_tags(&[
        "TITLE=With a cover",
        &picture_comment(3, "image/png", &image),
    ]);

    assert_eq!(
        open(&bytes).pictures(),
        [Picture {
            picture_type: 3,
            media_type: "image/png".into(),
            description: "what it shows".into(),
            data: image,
        }]
    );
}

// nornheim: SOFT-122/AC2
#[test]
fn picture_is_not_given_among_the_tags() {
    let bytes = with_tags(&[
        "TITLE=With a cover",
        &picture_comment(3, "image/png", &[1, 2, 3]),
    ]);

    assert_eq!(open(&bytes).tags(), [tag("title", "With a cover")]);
}

// nornheim: SOFT-122/AC2
#[test]
fn pictures_are_given_in_the_order_of_the_file() {
    let bytes = with_tags(&[
        &picture_comment(4, "image/jpeg", &[4; 10]),
        &picture_comment(3, "image/png", &[3; 10]),
    ]);

    let kinds: Vec<_> = open(&bytes)
        .pictures()
        .iter()
        .map(|picture| (picture.picture_type, picture.media_type.clone()))
        .collect();
    assert_eq!(
        kinds,
        [(4, "image/jpeg".to_owned()), (3, "image/png".to_owned())]
    );
}

// nornheim: SOFT-122/AC2
#[test]
fn picture_written_without_padding_and_in_lines_is_given_whole() {
    // Five bytes of image make a block that base64 pads.
    let block = picture_block(3, "image/png", "", &[9, 8, 7, 6, 5]);
    let padded = base64(&block);
    assert!(padded.ends_with('='), "{padded}");
    let plain = padded.trim_end_matches('=');
    let (first, second) = plain.split_at(20);
    let bytes = with_tags(&[&format!("metadata_block_picture={first}\r\n{second}")]);

    let pictures = open(&bytes).pictures().to_vec();

    assert_eq!(
        pictures
            .iter()
            .map(|picture| &picture.data)
            .collect::<Vec<_>>(),
        [&[9, 8, 7, 6, 5]]
    );
}

// nornheim: SOFT-122/AC2
#[test]
fn picture_that_is_not_base64_is_left_out_and_the_next_given() {
    let bytes = with_tags(&[
        "METADATA_BLOCK_PICTURE=this is {not} base64",
        &picture_comment(3, "image/png", &[5; 10]),
    ]);

    let data: Vec<_> = open(&bytes)
        .pictures()
        .iter()
        .map(|picture| picture.data.clone())
        .collect();
    assert_eq!(data, [vec![5; 10]]);
}

const GAINS: [&str; 4] = [
    "replaygain-track-gain",
    "replaygain-album-gain",
    "replaygain-track-peak",
    "replaygain-album-peak",
];

// nornheim: SOFT-122/AC4
#[test]
fn loudness_tags_of_opus_are_given_as_replaygain_five_decibels_up() {
    let bytes = file("tagged.opus");
    let opus = open(&bytes);

    // The file has -1280 and 256, in steps of 1/256 dB: -5 dB and 1 dB.
    assert_eq!(
        tags_named(opus.tags(), &GAINS),
        [
            ("replaygain-track-gain", "0.00 dB"),
            ("replaygain-album-gain", "6.00 dB"),
        ]
    );
}

// nornheim: SOFT-122/AC4
#[test]
fn loudness_tag_of_opus_is_given_in_the_place_of_a_replaygain_tag_of_the_file() {
    let bytes = with_tags(&[
        "REPLAYGAIN_TRACK_GAIN=-9.10 dB",
        "REPLAYGAIN_TRACK_PEAK=0.970000",
        "R128_TRACK_GAIN=-640",
    ]);

    // -640 steps are -2.5 dB. The peak is a measure of the samples and
    // stays.
    assert_eq!(
        tags_named(open(&bytes).tags(), &GAINS),
        [
            ("replaygain-track-peak", "0.970000"),
            ("replaygain-track-gain", "2.50 dB"),
        ]
    );
}

// nornheim: SOFT-122/AC4
#[test]
fn loudness_tag_of_opus_that_is_no_number_leaves_the_replaygain_tag_of_the_file() {
    let bytes = with_tags(&["REPLAYGAIN_ALBUM_GAIN=-9.10 dB", "R128_ALBUM_GAIN=loud"]);

    assert_eq!(
        tags_named(open(&bytes).tags(), &GAINS),
        [("replaygain-album-gain", "-9.10 dB")]
    );
}

// nornheim: SOFT-122/AC4
#[test]
fn loudness_tags_of_opus_are_not_given_under_their_own_names() {
    let bytes = with_tags(&["R128_TRACK_GAIN=0", "R128_ALBUM_GAIN=0"]);

    assert_eq!(
        open(&bytes).tags(),
        [
            tag("replaygain-track-gain", "5.00 dB"),
            tag("replaygain-album-gain", "5.00 dB"),
        ]
    );
}

// nornheim: SOFT-122/AC5
#[test]
fn file_opened_for_its_tags_only_gives_the_tags_and_pictures_it_gives_otherwise() {
    let bytes = with_tags(&[
        "TITLE=With a cover",
        &picture_comment(3, "image/png", &[1, 2, 3]),
    ]);
    let whole = open(&bytes);

    let for_tags = OpusFile::open(Cursor::new(bytes.as_slice()), true).expect("the file opens");

    assert_eq!(
        (for_tags.tags(), for_tags.pictures()),
        (whole.tags(), whole.pictures())
    );
}
