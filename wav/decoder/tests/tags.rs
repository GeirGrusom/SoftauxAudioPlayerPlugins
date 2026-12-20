//! The tags of a `LIST` chunk and of an ID3 chunk, and the pictures.

mod support;

use std::io::Cursor;

use softaux_wav::{Picture, Tag, Wav};
use softaux_wav_testing::{File, chunk, id3_tag, info, whole};

use support::*;

/// Four frames of 16-bit mono.
fn short() -> File {
    File::pcm(1, 44_100, 16, whole(&[1, 2, 3, 4], 2))
}

fn tag(key: &str, value: &str) -> Tag {
    Tag {
        key: key.into(),
        value: value.into(),
    }
}

fn tags_of(file: &[u8]) -> Vec<Tag> {
    Wav::open(Cursor::new(file), true).unwrap().tags().to_vec()
}

/// A file with a `LIST` chunk of these entries before its audio.
fn listed(entries: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut file = short();
    file.before.push((*b"LIST", info(entries)));
    file.bytes()
}

// nornheim: SOFT-137/AC1
#[test]
fn entries_of_an_info_list_are_given_under_the_standard_keys() {
    let file = listed(&[
        (b"INAM", b"Blue"),
        (b"IART", b"Someone"),
        (b"IPRD", b"Colours"),
        (b"ICRD", b"1998"),
        (b"ITRK", b"3"),
        (b"IGNR", b"Jazz"),
        (b"ICMT", b"From the tape"),
    ]);

    assert_eq!(
        tags_of(&file),
        [
            tag("title", "Blue"),
            tag("artist", "Someone"),
            tag("album", "Colours"),
            tag("date", "1998"),
            tag("track-number", "3"),
            tag("genre", "Jazz"),
            tag("comment", "From the tape"),
        ]
    );
}

// nornheim: SOFT-137/AC1
#[test]
fn track_number_as_ffmpeg_writes_it_is_given_as_the_track_number() {
    let file = listed(&[(b"IPRT", b"7")]);

    assert_eq!(tags_of(&file), [tag("track-number", "7")]);
}

// nornheim: SOFT-137/AC1
#[test]
fn entry_without_a_standard_key_is_given_under_its_name_in_lowercase() {
    let file = listed(&[(b"ISFT", b"A recorder")]);

    assert_eq!(tags_of(&file), [tag("isft", "A recorder")]);
}

// nornheim: SOFT-137/AC1
#[test]
fn entry_of_odd_length_is_followed_by_the_next_entry() {
    // "Blue" and its zero are five bytes, with one more after them.
    let file = listed(&[(b"INAM", b"Blue"), (b"IART", b"Someone")]);

    assert_eq!(
        tags_of(&file),
        [tag("title", "Blue"), tag("artist", "Someone")]
    );
}

// nornheim: SOFT-137/AC1
#[test]
fn text_filled_out_with_zeroes_and_spaces_is_given_without_them() {
    let file = listed(&[(b"INAM", b"  Blue \0\0\0\0")]);

    assert_eq!(tags_of(&file), [tag("title", "Blue")]);
}

// nornheim: SOFT-137/AC1
#[test]
fn text_in_utf_8_is_given_as_it_is() {
    let file = listed(&[(b"IART", "Björk — ヨ".as_bytes())]);

    assert_eq!(tags_of(&file), [tag("artist", "Björk — ヨ")]);
}

// nornheim: SOFT-137/AC2
#[test]
fn text_that_is_not_utf_8_is_read_as_windows_1252() {
    // "Bj\xF6rk \x96 \x80 5": o with dots, an en dash and the euro sign.
    let file = listed(&[(b"IART", b"Bj\xF6rk \x96 \x80 5")]);

    assert_eq!(tags_of(&file), [tag("artist", "Björk – € 5")]);
}

// nornheim: SOFT-137/AC3
#[test]
fn tags_of_an_id3_chunk_are_given_under_the_standard_keys() {
    let mut file = short();
    file.before.push((
        *b"id3 ",
        id3_tag(&[(b"TIT2", "Blue"), (b"TPE2", "Someone")], None),
    ));

    assert_eq!(
        tags_of(&file.bytes()),
        [tag("title", "Blue"), tag("album-artist", "Someone")]
    );
}

// nornheim: SOFT-137/AC3
#[test]
fn id3_chunk_named_in_capitals_is_read() {
    let mut file = short();
    file.before
        .push((*b"ID3 ", id3_tag(&[(b"TIT2", "Blue")], None)));

    assert_eq!(tags_of(&file.bytes()), [tag("title", "Blue")]);
}

// nornheim: SOFT-137/AC3
#[test]
fn picture_of_an_id3_chunk_is_given_with_its_type_media_type_and_bytes() {
    let mut file = short();
    file.before
        .push((*b"id3 ", id3_tag(&[], Some(("image/png", b"cover bytes")))));
    let file = file.bytes();

    let file = Wav::open(Cursor::new(&file), true).unwrap();
    assert_eq!(
        file.pictures(),
        [Picture {
            picture_type: 3,
            media_type: "image/png".into(),
            data: b"cover bytes".to_vec(),
        }]
    );
}

// nornheim: SOFT-137/AC4
#[test]
fn tag_in_both_chunks_is_given_once_with_the_value_of_the_id3_chunk() {
    let mut file = short();
    file.before
        .push((*b"LIST", info(&[(b"INAM", b"A title cut sh")])));
    file.before
        .push((*b"id3 ", id3_tag(&[(b"TIT2", "A title cut short")], None)));

    assert_eq!(tags_of(&file.bytes()), [tag("title", "A title cut short")]);
}

// nornheim: SOFT-137/AC4
#[test]
fn tag_in_the_info_list_alone_is_given_after_those_of_the_id3_chunk() {
    let mut file = short();
    file.before
        .push((*b"LIST", info(&[(b"ICMT", b"From the tape")])));
    file.before
        .push((*b"id3 ", id3_tag(&[(b"TIT2", "Blue")], None)));

    assert_eq!(
        tags_of(&file.bytes()),
        [tag("title", "Blue"), tag("comment", "From the tape")]
    );
}

// nornheim: SOFT-137/AC5
#[test]
fn tag_chunks_after_the_audio_are_read() {
    let mut file = short();
    file.after.push((*b"LIST", info(&[(b"INAM", b"Blue")])));
    file.after
        .push((*b"id3 ", id3_tag(&[(b"TPE1", "Someone")], None)));

    assert_eq!(
        tags_of(&file.bytes()),
        [tag("artist", "Someone"), tag("title", "Blue")]
    );
}

// nornheim: SOFT-137/AC5
#[test]
fn tag_chunk_after_audio_of_odd_length_is_read() {
    let mut file = File::pcm(1, 8000, 8, vec![128; 5]);
    file.after.push((*b"LIST", info(&[(b"INAM", b"Blue")])));

    assert_eq!(tags_of(&file.bytes()), [tag("title", "Blue")]);
}

// nornheim: SOFT-137/AC5
#[test]
fn tags_after_a_megabyte_of_audio_are_read_with_less_than_a_kilobyte_read() {
    let mut file = File::pcm(2, 44_100, 16, vec![0; 1024 * 1024]);
    file.after.push((*b"LIST", info(&[(b"INAM", b"Blue")])));
    let (source, count) = counted(file.bytes());

    Wav::open(source, true).unwrap();

    assert!(count.bytes.get() < 1024, "{} bytes read", count.bytes.get());
}

// nornheim: SOFT-137/AC5
#[test]
fn list_chunk_of_another_kind_gives_no_tags() {
    let mut file = short();
    let mut labels = b"adtl".to_vec();
    labels.extend(chunk(b"INAM", b"not a title\0"));
    file.before.push((*b"LIST", labels));

    assert_eq!(tags_of(&file.bytes()), []);
}

// nornheim: SOFT-137/AC6
#[test]
fn info_list_cut_short_gives_the_entries_before_the_cut() {
    let mut file = short();
    file.after
        .push((*b"LIST", info(&[(b"INAM", b"Blue"), (b"IART", b"Someone")])));
    let mut file = file.bytes();
    file.truncate(file.len() - 4);

    assert_eq!(tags_of(&file), [tag("title", "Blue")]);
}

// nornheim: SOFT-137/AC6
#[test]
fn file_whose_info_list_is_cut_short_plays_its_audio() {
    let mut file = short();
    file.after
        .push((*b"LIST", info(&[(b"INAM", b"Blue"), (b"IART", b"Someone")])));
    let mut file = file.bytes();
    file.truncate(file.len() - 4);

    assert_eq!(
        played(&file),
        [1.0, 2.0, 3.0, 4.0].map(|value| value / 32_768.0)
    );
}

// nornheim: SOFT-137/AC5
#[test]
fn file_opened_for_its_tags_gives_its_format_and_length() {
    let file = short().bytes();

    let file = Wav::open(Cursor::new(&file), true).unwrap();
    assert_eq!(file.info().frames, 4);
}
