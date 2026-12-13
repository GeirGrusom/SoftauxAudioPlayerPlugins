//! ID3 tags: version 2 (2.2, 2.3 and 2.4), and version 1 from the end of a
//! file, as the player's standard tag keys and pictures.
//!
//! MP3 files carry a version 2 tag at their start and DSF files at their
//! end, so the decoders for both read their tags with this crate. Where the
//! tag is in the file is theirs to know: what is read here is the tag's
//! bytes.

mod genres;

use genres::GENRES;

/// One tag: a standard key, or the frame's own name in lowercase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub key: String,
    pub value: String,
}

/// A picture as an ID3v2 tag holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// The type ID3v2 numbers it with: 3 is the front cover.
    pub picture_type: u8,
    pub media_type: String,
    /// The encoded image as stored.
    pub data: Vec<u8>,
}

/// What an ID3v2 tag holds that the player uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Id3v2 {
    pub tags: Vec<Tag>,
    pub pictures: Vec<Picture>,
}

/// The size of an ID3v2 tag's header, and of an ID3v1 tag.
pub const V2_HEADER: usize = 10;
pub const V1_SIZE: usize = 128;

/// A picture larger than this is left out, so that one file cannot use the
/// plugin's whole memory. It is the limit FLAC's format sets.
pub const LARGEST_PICTURE: usize = 16 * 1024 * 1024;

/// The length of the whole ID3v2 tag (header, body and footer) that `start`
/// begins with, or none when it does not begin with one.
pub fn v2_len(start: &[u8]) -> Option<u64> {
    let header = start.get(..V2_HEADER)?;
    let sizes = &header[6..10];
    if &header[..3] != b"ID3" || header[5] & 0x0f != 0 || sizes.iter().any(|&byte| byte >= 0x80) {
        return None;
    }
    let footer = if header[5] & 0x10 != 0 { 10 } else { 0 };
    Some(u64::from(syncsafe(sizes)) + 10 + footer)
}

/// A number stored seven bits to a byte.
fn syncsafe(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(0, |number, &byte| (number << 7) | u32::from(byte & 0x7f))
}

fn big_endian(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(0, |number, &byte| (number << 8) | u32::from(byte))
}

/// Undoes unsynchronisation: a zero byte after `0xff` was put there by the
/// writer and is taken out.
fn synchronised(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut after_ff = false;
    for &byte in bytes {
        if !(after_ff && byte == 0) {
            out.push(byte);
        }
        after_ff = byte == 0xff;
    }
    out
}

/// Text in one of the four encodings ID3v2 numbers 0 to 3. Text in an
/// encoding with another number is read as the first, Latin-1.
fn text(encoding: u8, bytes: &[u8]) -> String {
    let utf16 = |bytes: &[u8], big: bool| {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| {
                if big {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match encoding {
        1 => match bytes {
            [0xfe, 0xff, rest @ ..] => utf16(rest, true),
            [0xff, 0xfe, rest @ ..] => utf16(rest, false),
            // Without a byte order mark, which the format asks for, the
            // order most writers use.
            _ => utf16(bytes, false),
        },
        2 => utf16(bytes, true),
        3 => String::from_utf8_lossy(bytes).into_owned(),
        _ => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}

/// How many bytes end a text in the encoding: two zeroes for UTF-16.
fn terminator(encoding: u8) -> usize {
    if matches!(encoding, 1 | 2) { 2 } else { 1 }
}

/// Splits `bytes` at the first terminator of the encoding: what is before
/// it, and what is after. Without one, everything is before it.
fn terminated(encoding: u8, bytes: &[u8]) -> (&[u8], &[u8]) {
    let width = terminator(encoding);
    let end = bytes
        .chunks_exact(width)
        .position(|unit| unit.iter().all(|&byte| byte == 0));
    match end {
        Some(unit) => (&bytes[..unit * width], &bytes[(unit + 1) * width..]),
        None => (bytes, &[]),
    }
}

/// The values of a text frame: one, or several with terminators between
/// them, as version 2.4 writes them. Empty values are left out.
fn values(encoding: u8, mut bytes: &[u8]) -> Vec<String> {
    let mut values = Vec::new();
    while !bytes.is_empty() {
        let (value, rest) = terminated(encoding, bytes);
        let value = text(encoding, value);
        if !value.is_empty() {
            values.push(value);
        }
        bytes = rest;
    }
    values
}

/// The standard key for a text frame's name, or the name in lowercase.
/// Version 2.2 has three-letter names for the same frames.
fn standard_key(frame: &str) -> String {
    let key = match frame {
        "TIT2" | "TT2" => "title",
        "TPE1" | "TP1" => "artist",
        "TALB" | "TAL" => "album",
        "TPE2" | "TP2" => "album-artist",
        "TRCK" | "TRK" => "track-number",
        "TPOS" | "TPA" => "disc-number",
        "TDRC" | "TYER" | "TYE" => "date",
        "TCON" | "TCO" => "genre",
        _ => return frame.to_ascii_lowercase(),
    };
    key.to_owned()
}

/// The standard key for the description of a `TXXX` frame, or the
/// description in lowercase.
fn described_key(description: &str) -> String {
    let description = description.to_ascii_lowercase();
    let key = match description.as_str() {
        "replaygain_track_gain" => "replaygain-track-gain",
        "replaygain_track_peak" => "replaygain-track-peak",
        "replaygain_album_gain" => "replaygain-album-gain",
        "replaygain_album_peak" => "replaygain-album-peak",
        _ => return description,
    };
    key.to_owned()
}

/// A genre as text. ID3v2 may hold a number from the ID3v1 list of genres:
/// in brackets, with or without a name of its own after it, or bare. The
/// name after it is used when there is one, and the list's name otherwise.
fn genre(stored: &str) -> String {
    let named = |number: &str| -> Option<&str> {
        match number {
            "RX" => Some("Remix"),
            "CR" => Some("Cover"),
            _ => GENRES.get(number.parse::<usize>().ok()?).copied(),
        }
    };
    if let Some((number, own)) = stored
        .strip_prefix('(')
        .and_then(|rest| rest.split_once(')'))
    {
        if !own.is_empty() {
            return own.to_owned();
        }
        if let Some(name) = named(number) {
            return name.to_owned();
        }
    }
    if stored.bytes().all(|byte| byte.is_ascii_digit())
        && let Some(name) = named(stored)
    {
        return name.to_owned();
    }
    stored.to_owned()
}

/// The media type of a picture, from what the frame states. Version 2.2
/// states a three-letter format, and some writers put such a name where
/// 2.3 and 2.4 want a media type.
fn media_type(stated: &str) -> String {
    let stated = stated.to_ascii_lowercase();
    match stated.as_str() {
        "jpg" | "jpeg" | "image/jpg" => "image/jpeg".to_owned(),
        _ if stated.contains('/') || stated == "-->" => stated,
        _ => format!("image/{stated}"),
    }
}

/// One frame of a tag, with the flags that matter read.
struct Frame<'a> {
    name: &'a str,
    data: std::borrow::Cow<'a, [u8]>,
}

/// Goes through the frames of a tag's body. Ends at the padding, or at
/// anything that is not a frame.
struct Frames<'a> {
    body: &'a [u8],
    version: u8,
    /// Version 2.4: every frame is unsynchronised, by the tag's own flag.
    all_unsynchronised: bool,
}

impl<'a> Iterator for Frames<'a> {
    type Item = Frame<'a>;

    fn next(&mut self) -> Option<Frame<'a>> {
        loop {
            let (name_len, header_len) = if self.version == 2 { (3, 6) } else { (4, 10) };
            let header = self.body.get(..header_len)?;
            let name = std::str::from_utf8(&header[..name_len]).ok()?;
            if !name
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            {
                return None;
            }
            let sizes = &header[name_len..][..header_len.min(8) - name_len];
            let size = match self.version {
                // Some writers store a plain number where 2.4 wants seven
                // bits to a byte; a byte with its top bit set gives it away.
                4 if sizes.iter().all(|&byte| byte < 0x80) => syncsafe(sizes),
                _ => big_endian(sizes),
            } as usize;
            let flags = if self.version == 2 { 0 } else { header[9] };
            let stored = self.body.get(header_len..header_len + size)?;
            self.body = &self.body[header_len + size..];

            let (compressed, encrypted, grouped, unsynchronised, length_stated) = match self.version
            {
                3 => (
                    flags & 0x80 != 0,
                    flags & 0x40 != 0,
                    flags & 0x20 != 0,
                    false,
                    false,
                ),
                4 => (
                    flags & 0x08 != 0,
                    flags & 0x04 != 0,
                    flags & 0x40 != 0,
                    flags & 0x02 != 0 || self.all_unsynchronised,
                    flags & 0x01 != 0,
                ),
                _ => (false, false, false, false, false),
            };
            // What is compressed or encrypted cannot be read here.
            if compressed || encrypted {
                continue;
            }
            // A group byte and a stated length come before the contents.
            let extra = usize::from(grouped) + if length_stated { 4 } else { 0 };
            let Some(contents) = stored.get(extra..) else {
                continue;
            };
            let data = if unsynchronised {
                std::borrow::Cow::Owned(synchronised(contents))
            } else {
                std::borrow::Cow::Borrowed(contents)
            };
            return Some(Frame { name, data });
        }
    }
}

/// Reads a whole ID3v2 tag, from its header on. A tag of a version other
/// than 2.2, 2.3 and 2.4, or one that is compressed as a whole, gives
/// nothing.
pub fn read_v2(tag: &[u8]) -> Id3v2 {
    let mut read = Id3v2::default();
    let Some(length) = v2_len(tag) else {
        return read;
    };
    let version = tag[3];
    let flags = tag[5];
    let footer = if flags & 0x10 != 0 { 10 } else { 0 };
    let end = usize::try_from(length - footer).map_or(tag.len(), |end| end.min(tag.len()));
    let stored = &tag[V2_HEADER..end];
    if !(2..=4).contains(&version) || (version == 2 && flags & 0x40 != 0) {
        return read;
    }
    // Before 2.4 the whole body is unsynchronised at once.
    let unsynchronised = flags & 0x80 != 0;
    let whole = (unsynchronised && version < 4).then(|| synchronised(stored));
    let mut body: &[u8] = whole.as_deref().unwrap_or(stored);
    // The extended header holds nothing the player uses.
    if version >= 3 && flags & 0x40 != 0 {
        let Some(sizes) = body.get(..4) else {
            return read;
        };
        let skip = if version == 3 {
            big_endian(sizes) as usize + 4
        } else {
            syncsafe(sizes) as usize
        };
        body = body.get(skip..).unwrap_or(&[]);
    }

    let frames = Frames {
        body,
        version,
        all_unsynchronised: unsynchronised && version == 4,
    };
    for frame in frames {
        let Some((&encoding, rest)) = frame.data.split_first() else {
            continue;
        };
        match frame.name {
            "TXXX" | "TXX" => {
                let (description, value) = terminated(encoding, rest);
                let key = described_key(&text(encoding, description));
                for value in values(encoding, value) {
                    read.tags.push(Tag {
                        key: key.clone(),
                        value,
                    });
                }
            }
            "COMM" | "COM" => {
                // A language of three letters, a description, then the
                // comment. One with a description is a program's own note,
                // not the listener's comment.
                let Some(rest) = rest.get(3..) else { continue };
                let (description, value) = terminated(encoding, rest);
                if description.is_empty() {
                    read.tags
                        .extend(values(encoding, value).into_iter().map(|value| Tag {
                            key: "comment".to_owned(),
                            value,
                        }));
                }
            }
            "APIC" | "PIC" => {
                let (stated, rest) = if version == 2 {
                    let Some(format) = rest.get(..3) else {
                        continue;
                    };
                    (text(0, format), &rest[3..])
                } else {
                    let (stated, rest) = terminated(0, rest);
                    (text(0, stated), rest)
                };
                let Some((&picture_type, rest)) = rest.split_first() else {
                    continue;
                };
                let (_description, data) = terminated(encoding, rest);
                let media_type = media_type(&stated);
                // `-->` says that the frame holds a link and no image.
                if media_type == "-->" || data.is_empty() || data.len() > LARGEST_PICTURE {
                    continue;
                }
                read.pictures.push(Picture {
                    picture_type,
                    media_type,
                    data: data.to_vec(),
                });
            }
            name if name.starts_with('T') => {
                let key = standard_key(name);
                for value in values(encoding, rest) {
                    let value = if key == "genre" { genre(&value) } else { value };
                    read.tags.push(Tag {
                        key: key.clone(),
                        value,
                    });
                }
            }
            _ => {}
        }
    }
    read
}

/// Reads an ID3v1 tag: the last 128 bytes of a file, when they begin with
/// `TAG`. The text is Latin-1, filled out with zeroes or spaces.
pub fn read_v1(block: &[u8]) -> Option<Vec<Tag>> {
    if block.len() != V1_SIZE || &block[..3] != b"TAG" {
        return None;
    }
    let field = |bytes: &[u8]| {
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len());
        text(0, &bytes[..end]).trim_end().to_owned()
    };
    let mut tags = Vec::new();
    let mut add = |key: &str, value: String| {
        if !value.is_empty() {
            tags.push(Tag {
                key: key.to_owned(),
                value,
            });
        }
    };
    add("title", field(&block[3..33]));
    add("artist", field(&block[33..63]));
    add("album", field(&block[63..93]));
    add("date", field(&block[93..97]));
    // Version 1.1 keeps a track number in the comment's last byte, after a
    // zero.
    if block[125] == 0 && block[126] != 0 {
        add("comment", field(&block[97..125]));
        add("track-number", block[126].to_string());
    } else {
        add("comment", field(&block[97..127]));
    }
    if let Some(name) = GENRES.get(usize::from(block[127])) {
        add("genre", (*name).to_owned());
    }
    Some(tags)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes ID3v2 tags for the tests: enough of the format to show each
    /// thing the reader does.
    struct Writer {
        version: u8,
        flags: u8,
        body: Vec<u8>,
    }

    impl Writer {
        fn new(version: u8) -> Self {
            Self {
                version,
                flags: 0,
                body: Vec::new(),
            }
        }

        fn size(&self, size: usize) -> Vec<u8> {
            let size = size as u32;
            match self.version {
                2 => size.to_be_bytes()[1..].to_vec(),
                3 => size.to_be_bytes().to_vec(),
                _ => stored_syncsafe(size).to_vec(),
            }
        }

        /// A frame with the given second flag byte.
        fn flagged(mut self, name: &str, flags: u8, data: &[u8]) -> Self {
            self.body.extend_from_slice(name.as_bytes());
            let size = self.size(data.len());
            self.body.extend_from_slice(&size);
            if self.version > 2 {
                self.body.extend_from_slice(&[0, flags]);
            }
            self.body.extend_from_slice(data);
            self
        }

        fn frame(self, name: &str, data: &[u8]) -> Self {
            self.flagged(name, 0, data)
        }

        /// A text frame in Latin-1.
        fn text(self, name: &str, value: &str) -> Self {
            let mut data = vec![0];
            data.extend_from_slice(value.as_bytes());
            self.frame(name, &data)
        }

        /// Unsynchronises the whole body, as versions before 2.4 do.
        fn unsynchronised(mut self) -> Self {
            self.body = unsynchronise(&self.body);
            self.flags |= 0x80;
            self
        }

        fn finish(self) -> Vec<u8> {
            let mut tag = vec![b'I', b'D', b'3', self.version, 0, self.flags];
            tag.extend_from_slice(&stored_syncsafe(self.body.len() as u32));
            tag.extend_from_slice(&self.body);
            tag
        }
    }

    fn stored_syncsafe(number: u32) -> [u8; 4] {
        [21, 14, 7, 0].map(|shift| ((number >> shift) & 0x7f) as u8)
    }

    fn unsynchronise(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for &byte in bytes {
            out.push(byte);
            if byte == 0xff {
                out.push(0);
            }
        }
        out
    }

    fn tag(key: &str, value: &str) -> Tag {
        Tag {
            key: key.to_owned(),
            value: value.to_owned(),
        }
    }

    /// The one tag a text frame with the given encoding and bytes gives.
    fn title(encoding: u8, bytes: &[u8]) -> Vec<Tag> {
        let mut data = vec![encoding];
        data.extend_from_slice(bytes);
        read_v2(&Writer::new(4).frame("TIT2", &data).finish()).tags
    }

    fn picture_frame(media_type: &str, picture_type: u8, image: &[u8]) -> Vec<u8> {
        let mut data = vec![0];
        data.extend_from_slice(media_type.as_bytes());
        data.extend_from_slice(&[0, picture_type]);
        data.extend_from_slice(b"cover\0");
        data.extend_from_slice(image);
        data
    }

    #[test]
    fn length_of_a_tag_is_its_stated_size_and_its_header() {
        assert_eq!(
            v2_len(b"ID3\x04\x00\x00\x00\x00\x01\x05"),
            Some(128 + 5 + 10)
        );
    }

    #[test]
    fn length_of_a_tag_with_a_footer_counts_the_footer() {
        assert_eq!(
            v2_len(b"ID3\x04\x00\x10\x00\x00\x01\x05"),
            Some(128 + 5 + 20)
        );
    }

    #[test]
    fn start_that_is_no_tag_has_no_tag_length() {
        assert_eq!(v2_len(b"fLaC\x00\x00\x00\x22\x10\x00"), None);
    }

    #[test]
    fn text_in_latin_1_is_given_as_utf_8() {
        assert_eq!(title(0, b"Bl\xe5b\xe6r"), [tag("title", "Blåbær")]);
    }

    #[test]
    fn text_in_utf_16_with_a_byte_order_mark_is_given_as_utf_8() {
        let bytes = [0xff, 0xfe, b'B', 0, b'l', 0, 0xe5, 0];
        assert_eq!(title(1, &bytes), [tag("title", "Blå")]);
    }

    #[test]
    fn text_in_utf_16_with_the_mark_of_the_other_order_is_given_as_utf_8() {
        let bytes = [0xfe, 0xff, 0, b'B', 0, b'l', 0, 0xe5];
        assert_eq!(title(1, &bytes), [tag("title", "Blå")]);
    }

    #[test]
    fn text_in_big_endian_utf_16_is_given_as_utf_8() {
        assert_eq!(
            title(2, &[0, b'B', 0, b'l', 0, 0xe5]),
            [tag("title", "Blå")]
        );
    }

    #[test]
    fn text_in_utf_8_is_given_as_it_is() {
        assert_eq!(title(3, "Blåbær".as_bytes()), [tag("title", "Blåbær")]);
    }

    #[test]
    fn text_with_a_terminator_at_its_end_is_given_without_it() {
        assert_eq!(title(0, b"Blue\0"), [tag("title", "Blue")]);
    }

    #[test]
    fn text_frame_with_several_values_gives_a_tag_for_each() {
        let read = read_v2(&Writer::new(4).text("TPE1", "Ada\0Grace").finish());
        assert_eq!(read.tags, [tag("artist", "Ada"), tag("artist", "Grace")]);
    }

    #[test]
    fn frames_of_version_2_3_are_given_under_their_standard_keys() {
        let written = Writer::new(3)
            .text("TIT2", "So What")
            .text("TPE1", "Miles Davis")
            .text("TALB", "Kind of Blue")
            .text("TPE2", "Miles Davis Sextet")
            .text("TRCK", "1/5")
            .text("TPOS", "1/1")
            .text("TYER", "1959")
            .text("TCON", "Jazz")
            .finish();
        assert_eq!(
            read_v2(&written).tags,
            [
                tag("title", "So What"),
                tag("artist", "Miles Davis"),
                tag("album", "Kind of Blue"),
                tag("album-artist", "Miles Davis Sextet"),
                tag("track-number", "1/5"),
                tag("disc-number", "1/1"),
                tag("date", "1959"),
                tag("genre", "Jazz"),
            ]
        );
    }

    #[test]
    fn frames_of_version_2_2_are_given_under_their_standard_keys() {
        let written = Writer::new(2)
            .text("TT2", "So What")
            .text("TP1", "Miles Davis")
            .text("TAL", "Kind of Blue")
            .text("TP2", "Miles Davis Sextet")
            .text("TRK", "1/5")
            .text("TPA", "1/1")
            .text("TYE", "1959")
            .text("TCO", "Jazz")
            .finish();
        assert_eq!(
            read_v2(&written).tags,
            [
                tag("title", "So What"),
                tag("artist", "Miles Davis"),
                tag("album", "Kind of Blue"),
                tag("album-artist", "Miles Davis Sextet"),
                tag("track-number", "1/5"),
                tag("disc-number", "1/1"),
                tag("date", "1959"),
                tag("genre", "Jazz"),
            ]
        );
    }

    #[test]
    fn recording_time_of_version_2_4_is_given_as_the_date() {
        let read = read_v2(&Writer::new(4).text("TDRC", "1959-08-17").finish());
        assert_eq!(read.tags, [tag("date", "1959-08-17")]);
    }

    #[test]
    fn text_frame_without_a_standard_key_is_given_under_its_name_in_lowercase() {
        let read = read_v2(&Writer::new(4).text("TCOM", "Miles Davis").finish());
        assert_eq!(read.tags, [tag("tcom", "Miles Davis")]);
    }

    #[test]
    fn replaygain_in_a_described_frame_is_given_under_the_standard_key() {
        let written = Writer::new(4)
            .text("TXXX", "REPLAYGAIN_TRACK_GAIN\0-6.5 dB")
            .finish();
        assert_eq!(
            read_v2(&written).tags,
            [tag("replaygain-track-gain", "-6.5 dB")]
        );
    }

    #[test]
    fn described_frame_is_given_under_its_description_in_lowercase() {
        let written = Writer::new(4).text("TXXX", "MOOD\0Calm").finish();
        assert_eq!(read_v2(&written).tags, [tag("mood", "Calm")]);
    }

    #[test]
    fn comment_without_a_description_is_given_as_the_comment() {
        let written = Writer::new(3)
            .text("COMM", "eng\0From the 1997 reissue")
            .finish();
        assert_eq!(
            read_v2(&written).tags,
            [tag("comment", "From the 1997 reissue")]
        );
    }

    #[test]
    fn comment_with_a_description_is_left_out() {
        let written = Writer::new(3)
            .text("COMM", "engiTunNORM\0 0000044E")
            .text("TIT2", "So What")
            .finish();
        assert_eq!(read_v2(&written).tags, [tag("title", "So What")]);
    }

    #[test]
    fn genre_as_a_number_in_brackets_is_given_by_its_name() {
        let read = read_v2(&Writer::new(3).text("TCON", "(8)").finish());
        assert_eq!(read.tags, [tag("genre", "Jazz")]);
    }

    #[test]
    fn genre_as_a_number_with_a_name_after_it_is_given_by_that_name() {
        let read = read_v2(&Writer::new(3).text("TCON", "(8)Modal Jazz").finish());
        assert_eq!(read.tags, [tag("genre", "Modal Jazz")]);
    }

    #[test]
    fn genre_as_a_bare_number_is_given_by_its_name() {
        let read = read_v2(&Writer::new(4).text("TCON", "17").finish());
        assert_eq!(read.tags, [tag("genre", "Rock")]);
    }

    #[test]
    fn genre_as_a_number_outside_the_list_is_given_as_stored() {
        let read = read_v2(&Writer::new(4).text("TCON", "250").finish());
        assert_eq!(read.tags, [tag("genre", "250")]);
    }

    #[test]
    fn picture_is_given_with_its_type_media_type_and_bytes() {
        let image = [0xff, 0xd8, 0xff, 0xe0, 1, 2, 3];
        let written = Writer::new(3)
            .frame("APIC", &picture_frame("image/jpeg", 3, &image))
            .finish();
        assert_eq!(
            read_v2(&written).pictures,
            [Picture {
                picture_type: 3,
                media_type: "image/jpeg".to_owned(),
                data: image.to_vec(),
            }]
        );
    }

    #[test]
    fn picture_of_version_2_2_is_given_with_the_media_type_of_its_format() {
        let mut data = vec![0];
        data.extend_from_slice(b"PNG\x04back\0");
        data.extend_from_slice(&[0x89, b'P', b'N', b'G']);
        let written = Writer::new(2).frame("PIC", &data).finish();
        assert_eq!(
            read_v2(&written).pictures,
            [Picture {
                picture_type: 4,
                media_type: "image/png".to_owned(),
                data: vec![0x89, b'P', b'N', b'G'],
            }]
        );
    }

    #[test]
    fn picture_whose_media_type_is_a_format_name_is_given_as_a_media_type() {
        let written = Writer::new(3)
            .frame("APIC", &picture_frame("JPG", 3, &[1, 2, 3]))
            .finish();
        assert_eq!(read_v2(&written).pictures[0].media_type, "image/jpeg");
    }

    #[test]
    fn picture_that_is_a_link_is_left_out() {
        let written = Writer::new(3)
            .frame(
                "APIC",
                &picture_frame("-->", 3, b"http://example.org/cover.jpg"),
            )
            .finish();
        assert_eq!(read_v2(&written).pictures, []);
    }

    #[test]
    fn picture_larger_than_the_limit_is_left_out() {
        let image = vec![7; LARGEST_PICTURE + 1];
        let written = Writer::new(3)
            .frame("APIC", &picture_frame("image/png", 3, &image))
            .finish();
        assert_eq!(read_v2(&written).pictures, []);
    }

    #[test]
    fn tag_unsynchronised_as_a_whole_gives_the_same_picture_bytes() {
        let image = [0xff, 0xd8, 0xff, 0x00, 0xff, 0xe0];
        let written = Writer::new(3)
            .frame("APIC", &picture_frame("image/jpeg", 3, &image))
            .unsynchronised()
            .finish();
        assert_eq!(read_v2(&written).pictures[0].data, image);
    }

    #[test]
    fn frame_unsynchronised_by_itself_gives_the_same_picture_bytes() {
        let image = [0xff, 0xd8, 0xff, 0x00, 0xff, 0xe0];
        let stored = unsynchronise(&picture_frame("image/jpeg", 3, &image));
        let written = Writer::new(4).flagged("APIC", 0x02, &stored).finish();
        assert_eq!(read_v2(&written).pictures[0].data, image);
    }

    #[test]
    fn frame_with_a_stated_length_is_read_from_after_the_length() {
        let mut data = stored_syncsafe(8).to_vec();
        data.extend_from_slice(b"\0So What");
        let written = Writer::new(4).flagged("TIT2", 0x01, &data).finish();
        assert_eq!(read_v2(&written).tags, [tag("title", "So What")]);
    }

    #[test]
    fn compressed_frame_is_left_out_and_the_frames_after_it_are_read() {
        let written = Writer::new(3)
            .flagged("TALB", 0x80, &[0, 0, 0, 9, 1, 2, 3])
            .text("TIT2", "So What")
            .finish();
        assert_eq!(read_v2(&written).tags, [tag("title", "So What")]);
    }

    #[test]
    fn frames_after_an_extended_header_are_read() {
        let mut writer = Writer::new(3);
        writer.flags = 0x40;
        // Its size, which does not count the size itself, then six bytes.
        writer
            .body
            .extend_from_slice(&[0, 0, 0, 6, 0, 0, 0, 0, 0, 0]);
        let written = writer.text("TIT2", "So What").finish();
        assert_eq!(read_v2(&written).tags, [tag("title", "So What")]);
    }

    #[test]
    fn padding_after_the_frames_ends_the_tag() {
        let mut writer = Writer::new(3).text("TIT2", "So What");
        writer.body.extend_from_slice(&[0; 64]);
        assert_eq!(read_v2(&writer.finish()).tags, [tag("title", "So What")]);
    }

    #[test]
    fn frame_longer_than_the_tag_ends_the_tag_after_the_frames_before_it() {
        let mut writer = Writer::new(3).text("TIT2", "So What");
        writer.body.extend_from_slice(b"TALB\0\0\x10\0\0\0\0Kind");
        assert_eq!(read_v2(&writer.finish()).tags, [tag("title", "So What")]);
    }

    fn v1(track: Option<u8>, genre: u8) -> Vec<u8> {
        let mut block = b"TAG".to_vec();
        let mut field = |value: &[u8], size: usize| {
            block.extend_from_slice(value);
            block.resize(block.len() + size - value.len(), 0);
        };
        field(b"So What", 30);
        field(b"Miles Davis", 30);
        field(b"Kind of Blue   ", 30);
        field(b"1959", 4);
        match track {
            Some(track) => {
                field(b"Bl\xe5", 28);
                block.extend_from_slice(&[0, track]);
            }
            None => field(b"A comment of thirty bytes long", 30),
        }
        block.push(genre);
        block
    }

    #[test]
    fn version_1_tag_gives_its_fields_with_the_genre_by_name() {
        assert_eq!(
            read_v1(&v1(Some(3), 8)),
            Some(vec![
                tag("title", "So What"),
                tag("artist", "Miles Davis"),
                tag("album", "Kind of Blue"),
                tag("date", "1959"),
                tag("comment", "Blå"),
                tag("track-number", "3"),
                tag("genre", "Jazz"),
            ])
        );
    }

    #[test]
    fn version_1_tag_without_a_track_number_has_a_comment_of_thirty_bytes() {
        let tags = read_v1(&v1(None, 255)).unwrap();
        assert_eq!(
            tags.last(),
            Some(&tag("comment", "A comment of thirty bytes long"))
        );
    }

    #[test]
    fn block_that_does_not_begin_with_the_mark_is_no_version_1_tag() {
        assert_eq!(read_v1(&[0x55; V1_SIZE]), None);
    }
}
