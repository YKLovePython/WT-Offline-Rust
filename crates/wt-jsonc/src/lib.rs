//! Parse JSON with comments (`//` line comments and `/* ... */` block comments), the format
//! of the tuning files and of the patch definitions.
//!
//! Comments are blanked out outside string literals only; the rest goes to `serde_json`, so
//! error positions still match the file. Ported from WT-Offline `packages/jsonc`
//! (AGPL-3.0-or-later).

use serde::de::DeserializeOwned;

/// Remove comments while keeping the byte length and line breaks of the input.
pub fn strip_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        let ch = bytes[index];
        let next = bytes.get(index + 1).copied();
        if ch == b'"' {
            let end = string_end(bytes, index);
            out.extend_from_slice(&bytes[index..end]);
            index = end;
        } else if ch == b'/' && next == Some(b'/') {
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
        } else if ch == b'/' && next == Some(b'*') {
            let end = find_block_end(bytes, index + 2);
            for &byte in &bytes[index..end] {
                out.push(if byte == b'\n' { b'\n' } else { b' ' });
            }
            index = end;
        } else {
            out.push(ch);
            index += 1;
        }
    }
    // Every byte came from a valid UTF-8 string, and only ASCII bytes were rewritten.
    String::from_utf8(out).expect("input was valid UTF-8")
}

pub fn parse_jsonc(text: &str) -> serde_json::Result<serde_json::Value> {
    serde_json::from_str(&strip_comments(text))
}

pub fn parse_jsonc_as<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    serde_json::from_str(&strip_comments(text))
}

/// Index just past the closing quote of the string literal starting at `start`.
fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut index = start + 1;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            index += 2;
        } else if bytes[index] == b'"' {
            return index + 1;
        } else {
            index += 1;
        }
    }
    bytes.len()
}

/// Index just past `*/`, or the end of the input when it is unterminated.
fn find_block_end(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    while index + 1 < bytes.len() {
        if bytes[index] == b'*' && bytes[index + 1] == b'/' {
            return index + 2;
        }
        index += 1;
    }
    bytes.len()
}
