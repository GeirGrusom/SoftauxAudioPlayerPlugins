//! The IETF FLAC decoder test files, and decoding a whole file.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::PathBuf;

use md5::{Digest, Md5};
use softaux_flac::{Error, Reader};

/// A file of the IETF test suite, by its directory and the number its name
/// starts with. None when the files have not been fetched: see
/// `ci/fetch-test-files.sh`.
pub fn test_file(directory: &str, number: u32) -> Option<PathBuf> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../test-files")
        .join(directory);
    let prefix = format!("{number:02} - ");
    let listing = std::fs::read_dir(directory).ok()?;
    listing
        .map(|entry| entry.expect("listing the test files").path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(".flac"))
        })
}

/// Appends the samples of every block left in the stream to `audio`, as the
/// bytes FLAC's own checksum is taken over: the channels interleaved, each
/// sample little-endian in as many whole bytes as the bit depth needs.
pub fn append_rest<R: Read + Seek>(
    reader: &mut Reader<R>,
    audio: &mut Vec<u8>,
) -> Result<(), Error> {
    let bytes = reader.metadata().stream_info.bits_per_sample.div_ceil(8) as usize;
    while let Some(block) = reader.next_block()? {
        for index in 0..block.len() {
            for channel in 0..block.channels() {
                audio.extend_from_slice(&block.channel(channel)[index].to_le_bytes()[..bytes]);
            }
        }
    }
    Ok(())
}

/// The MD5 of all the audio of a file, decoded from the start.
pub fn decoded_md5(path: &std::path::Path) -> Result<[u8; 16], Error> {
    let mut reader = Reader::open(File::open(path)?)?;
    let mut audio = Vec::new();
    append_rest(&mut reader, &mut audio)?;
    Ok(Md5::digest(&audio).into())
}

/// The MD5 the file states for its audio.
pub fn stated_md5(path: &std::path::Path) -> [u8; 16] {
    Reader::open(File::open(path).expect("opening the test file"))
        .expect("reading the metadata")
        .metadata()
        .stream_info
        .md5
}
