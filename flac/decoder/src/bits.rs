//! Reading a frame's bits, most significant first.

/// The bytes given ended before the value did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutOfData;

pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    /// Index of the next byte to take into `buffer`.
    next: usize,
    /// Unread bits, from the top. The bits below the `bits` unread ones are
    /// zero.
    buffer: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            next: 0,
            buffer: 0,
            bits: 0,
        }
    }

    fn refill(&mut self) {
        while self.bits <= 56 && self.next < self.data.len() {
            self.buffer |= u64::from(self.data[self.next]) << (56 - self.bits);
            self.next += 1;
            self.bits += 8;
        }
    }

    /// The next `count` bits as an unsigned number. `count` is at most 56.
    #[inline]
    pub(crate) fn unsigned(&mut self, count: u32) -> Result<u64, OutOfData> {
        debug_assert!(count <= 56);
        if count == 0 {
            return Ok(0);
        }
        if self.bits < count {
            self.refill();
            if self.bits < count {
                return Err(OutOfData);
            }
        }
        let value = self.buffer >> (64 - count);
        self.buffer <<= count;
        self.bits -= count;
        Ok(value)
    }

    /// The next `count` bits as a two's complement number. `count` is at
    /// most 56; none gives zero.
    #[inline]
    pub(crate) fn signed(&mut self, count: u32) -> Result<i64, OutOfData> {
        if count == 0 {
            return Ok(0);
        }
        let value = self.unsigned(count)?;
        Ok(((value << (64 - count)) as i64) >> (64 - count))
    }

    /// The number of zero bits before the next one bit, which is consumed.
    #[inline]
    pub(crate) fn unary(&mut self) -> Result<u32, OutOfData> {
        let mut count = 0u32;
        loop {
            if self.bits == 0 {
                self.refill();
                if self.bits == 0 {
                    return Err(OutOfData);
                }
            }
            if self.buffer == 0 {
                count = count.saturating_add(self.bits);
                self.bits = 0;
                continue;
            }
            let zeros = self.buffer.leading_zeros();
            self.buffer = self.buffer.checked_shl(zeros + 1).unwrap_or(0);
            self.bits -= zeros + 1;
            return Ok(count.saturating_add(zeros));
        }
    }

    /// Skips to the next byte boundary and returns the bits passed over.
    pub(crate) fn align(&mut self) -> Result<u64, OutOfData> {
        self.unsigned(self.bits % 8)
    }

    /// How many whole bytes have been consumed. Meaningful at a byte
    /// boundary.
    pub(crate) fn bytes_consumed(&self) -> usize {
        self.next - (self.bits / 8) as usize
    }
}
