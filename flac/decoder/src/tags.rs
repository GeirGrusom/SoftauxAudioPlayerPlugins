//! Vorbis comment fields as the player's standard tag keys.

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
