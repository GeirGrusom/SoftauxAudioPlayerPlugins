//! Vorbis comments, the tags of FLAC and of the formats in Ogg, as the
//! player's standard tag keys, and the picture block that goes with them.
//!
//! The FLAC and the Opus decoder read their tags with this, so that a
//! field has the same key whichever file it is in.

/// One tag: a standard key, or the format's own field name in lowercase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub key: String,
    pub value: String,
}

/// The tag key for a Vorbis comment field name. Field names are matched
/// without regard to case; one that has no standard key is passed through in
/// lowercase.
pub fn standard_key(field: &str) -> String {
    let field = field.to_ascii_lowercase();
    let key = match field.as_str() {
        "albumartist" | "album artist" => "album-artist",
        "tracknumber" => "track-number",
        "discnumber" => "disc-number",
        "description" => "comment",
        "replaygain_track_gain" => "replaygain-track-gain",
        "replaygain_track_peak" => "replaygain-track-peak",
        "replaygain_album_gain" => "replaygain-album-gain",
        "replaygain_album_peak" => "replaygain-album-peak",
        // `title`, `artist`, `album`, `date`, `genre` and `comment` are the
        // standard keys already.
        _ => return field,
    };
    key.to_owned()
}

/// An image stored in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// The picture type as the format numbers it: 3 is the front cover.
    pub picture_type: u32,
    pub media_type: String,
    pub description: String,
    /// The encoded image, as stored.
    pub data: Vec<u8>,
}

/// Takes pieces off the front of a block's body.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn bytes(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn u32_be(&mut self) -> Option<u32> {
        let bytes = self.bytes(4)?;
        Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u32_le(&mut self) -> Option<u32> {
        let bytes = self.bytes(4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

/// The comments of a block of Vorbis comments: FLAC's `VORBIS_COMMENT`
/// block, or what follows the eight bytes an `OpusTags` packet begins with. A comment without `=` or that
/// is not UTF-8 is left out. A block that is cut short gives the comments
/// that are whole.
pub fn parse_comments(body: &[u8]) -> Vec<(String, String)> {
    let mut fields = Fields(body);
    let mut comments = Vec::new();
    let header = (|| {
        let vendor_length = fields.u32_le()?;
        fields.bytes(vendor_length as usize)?;
        fields.u32_le()
    })();
    let Some(count) = header else {
        return comments;
    };
    for _ in 0..count {
        let Some(comment) = fields
            .u32_le()
            .and_then(|length| fields.bytes(length as usize))
        else {
            break;
        };
        let Ok(comment) = std::str::from_utf8(comment) else {
            continue;
        };
        if let Some((field, value)) = comment.split_once('=') {
            comments.push((field.to_owned(), value.to_owned()));
        }
    }
    comments
}

/// The picture of a FLAC `PICTURE` block, which a Vorbis comment field
/// named `METADATA_BLOCK_PICTURE` also holds, written as base64; none when
/// the block is malformed or holds a link to an image instead of an image.
pub fn parse_picture(body: &[u8]) -> Option<Picture> {
    let mut fields = Fields(body);
    let picture_type = fields.u32_be()?;
    let media_type_length = fields.u32_be()?;
    let media_type = std::str::from_utf8(fields.bytes(media_type_length as usize)?).ok()?;
    let description_length = fields.u32_be()?;
    let description = String::from_utf8_lossy(fields.bytes(description_length as usize)?);
    // Width, height, colour depth and number of colours.
    fields.bytes(16)?;
    let data_length = fields.u32_be()?;
    let data = fields.bytes(data_length as usize)?;
    if media_type == "-->" {
        return None;
    }
    Some(Picture {
        picture_type,
        media_type: media_type.to_owned(),
        description: description.into_owned(),
        data: data.to_vec(),
    })
}
