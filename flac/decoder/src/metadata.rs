//! Everything before the first frame: the marker and the metadata blocks.

use std::io::{ErrorKind, Read, Seek, SeekFrom};

use crate::Error;
use crate::tags::{Tag, standard_key};

const MARKER: &[u8; 4] = b"fLaC";
/// Length of an ID3v2 header, and of its footer when it has one.
const ID3_HEADER: u64 = 10;

const STREAMINFO: u8 = 0;
const SEEKTABLE: u8 = 3;
const VORBIS_COMMENT: u8 = 4;
const PICTURE: u8 = 6;

const STREAMINFO_LENGTH: u64 = 34;
const SEEK_POINT_LENGTH: usize = 18;
/// The sample number of a seek point that only reserves space.
const PLACEHOLDER: u64 = u64::MAX;

/// The properties of the stream, from its `STREAMINFO` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInfo {
    /// Smallest and largest number of samples in a frame. Equal in a stream
    /// with a fixed block size.
    pub min_block_size: u32,
    pub max_block_size: u32,
    /// Smallest and largest frame in bytes; 0 when not known.
    pub min_frame_size: u32,
    pub max_frame_size: u32,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits_per_sample: u32,
    /// Samples per channel in the stream; none when the file says 0, which
    /// stands for "unknown".
    pub total_samples: Option<u64>,
    /// MD5 of the decoded audio; all zero when not computed.
    pub md5: [u8; 16],
}

/// A place in the stream to start looking from when seeking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekPoint {
    /// The first sample of the frame the point is for.
    pub sample: u64,
    /// Where that frame starts, in bytes from the first frame.
    pub offset: u64,
    /// How many samples the frame holds.
    pub samples: u32,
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

/// What the metadata blocks of a stream hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    pub stream_info: StreamInfo,
    /// Seek points in file order, without placeholders.
    pub seek_table: Vec<SeekPoint>,
    /// Vorbis comments as field name and value, in file order.
    pub comments: Vec<(String, String)>,
    pub pictures: Vec<Picture>,
    /// Byte position of the first frame.
    pub first_frame: u64,
    /// Size of the source in bytes.
    pub size: u64,
}

impl Metadata {
    /// The comments as tags, each field name mapped to its standard key.
    pub fn tags(&self) -> Vec<Tag> {
        self.comments
            .iter()
            .map(|(field, value)| Tag {
                key: standard_key(field),
                value: value.clone(),
            })
            .collect()
    }
}

/// Reads as much of `buffer` as the source has, and returns how much.
fn read_available<R: Read>(source: &mut R, buffer: &mut [u8]) -> Result<usize, Error> {
    let mut filled = 0;
    while filled < buffer.len() {
        match source.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(filled)
}

/// Reads the FLAC marker, which is at the start or directly after an ID3v2
/// tag, and returns the position after it. None when the marker is not
/// there. Reads the marker and, when there is a tag, its ten-byte header;
/// nothing else.
fn read_marker<R: Read + Seek>(source: &mut R) -> Result<Option<u64>, Error> {
    source.seek(SeekFrom::Start(0))?;
    let mut start = [0u8; 4];
    if read_available(source, &mut start)? < start.len() {
        return Ok(None);
    }
    if &start == MARKER {
        return Ok(Some(4));
    }
    if &start[..3] != b"ID3" {
        return Ok(None);
    }
    let mut rest = [0u8; 6];
    if read_available(source, &mut rest)? < rest.len() {
        return Ok(None);
    }
    let flags = rest[1];
    // Four bytes of seven bits each.
    let length = rest[2..]
        .iter()
        .fold(0u64, |length, &byte| (length << 7) | u64::from(byte & 0x7f));
    let footer = if flags & 0x10 != 0 { ID3_HEADER } else { 0 };
    let position = ID3_HEADER + length + footer;
    source.seek(SeekFrom::Start(position))?;
    let mut marker = [0u8; 4];
    let found = read_available(source, &mut marker)? == marker.len() && &marker == MARKER;
    Ok(found.then_some(position + 4))
}

/// Whether the source holds a FLAC stream: the marker at the start, or
/// directly after an ID3v2 tag. Reads the marker and, when there is a tag,
/// its ten-byte header; nothing else.
pub fn is_flac<R: Read + Seek>(source: &mut R) -> Result<bool, Error> {
    Ok(read_marker(source)?.is_some())
}

fn block_name(block_type: u8) -> &'static str {
    match block_type {
        0 => "STREAMINFO",
        1 => "PADDING",
        2 => "APPLICATION",
        3 => "SEEKTABLE",
        4 => "VORBIS_COMMENT",
        5 => "CUESHEET",
        6 => "PICTURE",
        _ => "unknown",
    }
}

fn cut_short() -> Error {
    Error::Invalid("the file ends inside the metadata".into())
}

fn read_exactly<R: Read>(source: &mut R, buffer: &mut [u8]) -> Result<(), Error> {
    if read_available(source, buffer)? < buffer.len() {
        return Err(cut_short());
    }
    Ok(())
}

/// Reads the marker and every metadata block, and leaves the source at the
/// first frame. Nothing at or after the first frame is read.
pub fn read_metadata<R: Read + Seek>(source: &mut R) -> Result<Metadata, Error> {
    let size = source.seek(SeekFrom::End(0))?;
    let Some(mut position) = read_marker(source)? else {
        return Err(Error::NotFlac);
    };

    let mut stream_info = None;
    let mut seek_table = Vec::new();
    let mut comments = None;
    let mut pictures = Vec::new();
    loop {
        let mut header = [0u8; 4];
        read_exactly(source, &mut header)?;
        position += 4;
        let last = header[0] & 0x80 != 0;
        let block_type = header[0] & 0x7f;
        let length = u64::from(u32::from_be_bytes([0, header[1], header[2], header[3]]));
        let left = size.saturating_sub(position);
        if length > left {
            return Err(Error::Invalid(format!(
                "the {} block declares {length} bytes, and the file has {left} left",
                block_name(block_type)
            )));
        }
        if stream_info.is_none() && block_type != STREAMINFO {
            return Err(Error::Invalid(format!(
                "the first metadata block is {}, not STREAMINFO",
                block_name(block_type)
            )));
        }

        let wanted = match block_type {
            STREAMINFO => stream_info.is_none(),
            SEEKTABLE => seek_table.is_empty(),
            VORBIS_COMMENT => comments.is_none(),
            PICTURE => true,
            _ => false,
        };
        if wanted {
            // The length is at most what is left of the file, checked above.
            let mut body = vec![0u8; length as usize];
            read_exactly(source, &mut body)?;
            match block_type {
                STREAMINFO => stream_info = Some(parse_stream_info(&body)?),
                SEEKTABLE => seek_table = parse_seek_table(&body),
                VORBIS_COMMENT => comments = Some(parse_comments(&body)),
                _ => pictures.extend(parse_picture(&body)),
            }
        } else {
            source.seek(SeekFrom::Start(position + length))?;
        }
        position += length;
        if last {
            break;
        }
    }

    // The first block is STREAMINFO or the loop has returned.
    let stream_info = stream_info.ok_or_else(cut_short)?;
    Ok(Metadata {
        stream_info,
        seek_table,
        comments: comments.unwrap_or_default(),
        pictures,
        first_frame: position,
        size,
    })
}

fn parse_stream_info(body: &[u8]) -> Result<StreamInfo, Error> {
    if body.len() as u64 != STREAMINFO_LENGTH {
        return Err(Error::Invalid(format!(
            "STREAMINFO is {} bytes, not {STREAMINFO_LENGTH}",
            body.len()
        )));
    }
    let min_block_size = u32::from(u16::from_be_bytes([body[0], body[1]]));
    let max_block_size = u32::from(u16::from_be_bytes([body[2], body[3]]));
    let min_frame_size = u32::from_be_bytes([0, body[4], body[5], body[6]]);
    let max_frame_size = u32::from_be_bytes([0, body[7], body[8], body[9]]);
    // 20 bits of sample rate, 3 of channels, 5 of bit depth, 36 of length.
    let packed = u64::from_be_bytes([
        body[10], body[11], body[12], body[13], body[14], body[15], body[16], body[17],
    ]);
    let sample_rate = (packed >> 44) as u32;
    let channels = ((packed >> 41) & 0x7) as u32 + 1;
    let bits_per_sample = ((packed >> 36) & 0x1f) as u32 + 1;
    let total_samples = packed & 0xf_ffff_ffff;
    let mut md5 = [0u8; 16];
    md5.copy_from_slice(&body[18..34]);

    let invalid = |field: &str, value: u32, rule: &str| {
        Err(Error::Invalid(format!(
            "STREAMINFO gives a {field} of {value}, which {rule}"
        )))
    };
    if sample_rate == 0 {
        return invalid("sample rate", sample_rate, "is not audio");
    }
    if min_block_size < 16 {
        return invalid("minimum block size", min_block_size, "is below 16");
    }
    if max_block_size < min_block_size {
        return invalid(
            "maximum block size",
            max_block_size,
            "is below the minimum block size",
        );
    }
    if bits_per_sample < 4 {
        return invalid("bit depth", bits_per_sample, "is below 4");
    }

    Ok(StreamInfo {
        min_block_size,
        max_block_size,
        min_frame_size,
        max_frame_size,
        sample_rate,
        channels,
        bits_per_sample,
        total_samples: (total_samples != 0).then_some(total_samples),
        md5,
    })
}

fn parse_seek_table(body: &[u8]) -> Vec<SeekPoint> {
    body.as_chunks::<SEEK_POINT_LENGTH>()
        .0
        .iter()
        .map(|point| SeekPoint {
            sample: u64::from_be_bytes([
                point[0], point[1], point[2], point[3], point[4], point[5], point[6], point[7],
            ]),
            offset: u64::from_be_bytes([
                point[8], point[9], point[10], point[11], point[12], point[13], point[14],
                point[15],
            ]),
            samples: u32::from(u16::from_be_bytes([point[16], point[17]])),
        })
        .filter(|point| point.sample != PLACEHOLDER)
        .collect()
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

/// The comments of a `VORBIS_COMMENT` block. A comment without `=` or that
/// is not UTF-8 is left out. A block that is cut short gives the comments
/// that are whole.
fn parse_comments(body: &[u8]) -> Vec<(String, String)> {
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

/// The picture of a `PICTURE` block; none when the block is malformed or
/// holds a link to an image instead of an image.
fn parse_picture(body: &[u8]) -> Option<Picture> {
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
