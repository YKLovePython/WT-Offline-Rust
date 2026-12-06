//! Little-endian byte cursor and growable buffer, with the format's variable-length integers.

use crate::error::{BlkError, Result};

pub struct ByteReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ByteReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.offset
    }

    pub fn offset(&self) -> usize {
        self.offset
    }

    pub fn u8(&mut self) -> Result<u8> {
        self.require(1)?;
        let value = self.bytes[self.offset];
        self.offset += 1;
        Ok(value)
    }

    pub fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        self.require(length)?;
        let slice = &self.bytes[self.offset..self.offset + length];
        self.offset += length;
        Ok(slice)
    }

    /// Unsigned LEB128: 7 bits per byte, least significant group first, high bit = more bytes follow.
    pub fn var_uint(&mut self) -> Result<u32> {
        let mut value: u64 = 0;
        for shift in (0..35).step_by(7) {
            let byte = self.u8()?;
            value |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return u32::try_from(value).map_err(|_| {
                    BlkError::new(format!(
                        "variable-length integer at offset {} does not fit in 32 bits",
                        self.offset
                    ))
                });
            }
        }
        Err(BlkError::new(format!(
            "variable-length integer at offset {} is too long",
            self.offset
        )))
    }

    fn require(&self, length: usize) -> Result<()> {
        if length > self.remaining() {
            return Err(BlkError::new(format!(
                "unexpected end of data: need {length} bytes at offset {}, have {}",
                self.offset,
                self.remaining()
            )));
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct ByteWriter {
    buffer: Vec<u8>,
}

impl ByteWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buffer: Vec::with_capacity(capacity),
        }
    }

    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buffer
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buffer
    }

    pub fn u8(&mut self, value: u8) {
        self.buffer.push(value);
    }

    pub fn u32(&mut self, value: u32) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    pub fn bytes(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    /// Unsigned LEB128, see [`ByteReader::var_uint`].
    pub fn var_uint(&mut self, mut value: u32) {
        loop {
            let group = (value & 0x7f) as u8;
            value >>= 7;
            self.buffer
                .push(if value > 0 { group | 0x80 } else { group });
            if value == 0 {
                return;
            }
        }
    }

    /// Pad with zero bytes until the length is a multiple of `alignment`.
    pub fn align(&mut self, alignment: usize) {
        while self.buffer.len() % alignment != 0 {
            self.buffer.push(0);
        }
    }
}
