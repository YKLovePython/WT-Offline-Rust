//! XOR obfuscation applied to the compressed payload of a container.
//!
//! The first 16 bytes are XORed with a fixed key; if the payload is at least 32 bytes long,
//! the 16 bytes ending at the last 4-byte boundary are XORed with the same key words in
//! reverse word order. The operation is its own inverse.

const SIZE_MASK: usize = 0x03ff_ffff;

const KEY_WORDS: [[u8; 4]; 4] = [
    [0x55, 0xaa, 0x55, 0xaa],
    [0x0f, 0xf0, 0x0f, 0xf0],
    [0x55, 0xaa, 0x55, 0xaa],
    [0x48, 0x12, 0x48, 0x12],
];

fn head_key() -> [u8; 16] {
    let mut key = [0u8; 16];
    for (index, word) in KEY_WORDS.iter().enumerate() {
        key[index * 4..index * 4 + 4].copy_from_slice(word);
    }
    key
}

fn tail_key() -> [u8; 16] {
    let mut key = [0u8; 16];
    for (index, word) in KEY_WORDS.iter().rev().enumerate() {
        key[index * 4..index * 4 + 4].copy_from_slice(word);
    }
    key
}

pub fn toggle_obfuscation(payload: &[u8]) -> Vec<u8> {
    let mut buffer = payload.to_vec();
    let size = buffer.len() & SIZE_MASK;
    if size >= 16 {
        xor_into(&mut buffer, 0, &head_key());
    }
    if size >= 32 {
        let start = (size & 0x03ff_fffc) - 16;
        xor_into(&mut buffer, start, &tail_key());
    }
    buffer
}

fn xor_into(buffer: &mut [u8], start: usize, key: &[u8; 16]) {
    for (index, key_byte) in key.iter().enumerate() {
        buffer[start + index] ^= key_byte;
    }
}
