//! Byte patterns as written in patch definitions: hex bytes separated by spaces, `??` for a
//! byte that is not fixed, e.g. `48 83 3d ?? ?? ?? ?? 00`.
//!
//! In a signature or an expected original, `??` matches any byte. In the bytes an edit writes,
//! `??` is a hole that a fixup fills (`crate::fixups`).

use crate::error::{Error, Result};

pub const WILDCARD: &str = "??";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BytePattern {
    /// The fixed bytes; 0 where the pattern has a wildcard.
    pub bytes: Vec<u8>,
    /// `true` where the byte is fixed.
    pub fixed: Vec<bool>,
}

impl BytePattern {
    pub fn parse(text: &str) -> Result<Self> {
        let tokens: Vec<&str> = text.split_whitespace().collect();
        if tokens.is_empty() {
            return Err(Error::definition("a byte pattern is empty"));
        }
        let mut bytes = Vec::with_capacity(tokens.len());
        let mut fixed = Vec::with_capacity(tokens.len());
        for token in tokens {
            if token == WILDCARD {
                bytes.push(0);
                fixed.push(false);
            } else if token.len() == 2 && token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                bytes.push(u8::from_str_radix(token, 16).expect("validated hex"));
                fixed.push(true);
            } else {
                return Err(Error::definition(format!(
                    "a byte pattern token must be a hex byte or {WILDCARD}, got {token:?}"
                )));
            }
        }
        Ok(Self { bytes, fixed })
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Whether the whole pattern matches `data` starting at `start`.
    pub fn matches_at(&self, data: &[u8], start: usize) -> bool {
        if start > data.len() || data.len() - start < self.bytes.len() {
            return false;
        }
        self.fixed
            .iter()
            .zip(&self.bytes)
            .enumerate()
            .all(|(index, (is_fixed, byte))| !is_fixed || data[start + index] == *byte)
    }

    /// The longest run of fixed bytes and its position, used as the search anchor.
    pub fn longest_fixed_run(&self) -> Result<(usize, &[u8])> {
        let mut best = (0usize, 0usize);
        let mut run_start = 0usize;
        for (index, is_fixed) in self.fixed.iter().enumerate() {
            if !is_fixed {
                run_start = index + 1;
            } else if index + 1 - run_start > best.1 {
                best = (run_start, index + 1 - run_start);
            }
        }
        if best.1 == 0 {
            return Err(Error::definition(
                "a signature pattern has no fixed bytes to search for",
            ));
        }
        Ok((best.0, &self.bytes[best.0..best.0 + best.1]))
    }

    pub fn format(&self) -> String {
        self.bytes
            .iter()
            .zip(&self.fixed)
            .map(|(byte, is_fixed)| {
                if *is_fixed {
                    format!("{byte:02x}")
                } else {
                    WILDCARD.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub fn format_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every start index where `needle` occurs in `haystack`.
pub fn find_all(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut from = 0usize;
    while from + needle.len() <= haystack.len() {
        match haystack[from..]
            .windows(needle.len())
            .position(|window| window == needle)
        {
            Some(offset) => {
                found.push(from + offset);
                from += offset + 1;
            }
            None => break,
        }
    }
    found
}
