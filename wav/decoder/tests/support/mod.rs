//! What the tests of whole files share: opening a file, playing it, and
//! counting what is read from it.

#![allow(dead_code, reason = "each test binary uses its own part of this")]

use std::cell::Cell;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::rc::Rc;

use softaux_wav::{Error, Wav};

pub fn open(file: &[u8]) -> Wav<Cursor<&[u8]>> {
    Wav::open(Cursor::new(file), false).unwrap()
}

/// Everything from where the file is to its end, one value for each
/// channel in turn.
pub fn rest<R: Read + Seek>(file: &mut Wav<R>) -> Vec<f32> {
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

pub fn played(file: &[u8]) -> Vec<f32> {
    rest(&mut open(file))
}

/// Why a file that breaks the format's rules was refused.
pub fn invalid(file: &[u8]) -> String {
    match Wav::open(Cursor::new(file), false) {
        Err(Error::Invalid(reason)) => reason,
        Err(other) => panic!("refused for another reason: {other:?}"),
        Ok(_) => panic!("the file was opened"),
    }
}

/// Why a file of a kind that is not played was refused.
pub fn unsupported(file: &[u8]) -> String {
    match Wav::open(Cursor::new(file), false) {
        Err(Error::Unsupported(reason)) => reason,
        Err(other) => panic!("refused for another reason: {other:?}"),
        Ok(_) => panic!("the file was opened"),
    }
}

/// How often a source was read from, and how many bytes were read.
#[derive(Clone, Default)]
pub struct Count {
    pub reads: Rc<Cell<u64>>,
    pub bytes: Rc<Cell<u64>>,
}

/// A source that counts what is read from it.
pub struct Counted {
    inner: Cursor<Vec<u8>>,
    count: Count,
}

pub fn counted(file: Vec<u8>) -> (Counted, Count) {
    let count = Count::default();
    let source = Counted {
        inner: Cursor::new(file),
        count: count.clone(),
    };
    (source, count)
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        self.count.reads.set(self.count.reads.get() + 1);
        self.count.bytes.set(self.count.bytes.get() + read as u64);
        Ok(read)
    }
}

impl Seek for Counted {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}
