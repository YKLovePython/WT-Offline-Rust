//! Password hashes for local accounts: scrypt with a per-account random salt, the scheme the
//! upstream server writes (`scrypt$<salt hex>$<hash hex>`).

use scrypt::{scrypt, Params};

use crate::error::{Result, ServerError};
use crate::util::{hex_encode, random_bytes};

const SALT_BYTES: usize = 16;
const KEY_BYTES: usize = 32;
/// Node's `crypto.scryptSync` defaults: N = 2^14, r = 8, p = 1.
const LOG_N: u8 = 14;
const R: u32 = 8;
const P: u32 = 1;

pub fn hash_password(password: &str) -> Result<String> {
    let mut salt = [0u8; SALT_BYTES];
    random_bytes(&mut salt)
        .map_err(|error| ServerError::Message(format!("no random source: {error}")))?;
    let hash = derive(password, &salt, KEY_BYTES)?;
    Ok(format!(
        "scrypt${}${}",
        hex_encode(&salt),
        hex_encode(&hash)
    ))
}

pub fn verify_password(password: &str, stored: &str) -> bool {
    let mut parts = stored.split('$');
    if parts.next() != Some("scrypt") {
        return false;
    }
    let (Some(salt), Some(expected)) = (parts.next(), parts.next()) else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    let (Some(salt), Some(expected)) = (hex_decode(salt), hex_decode(expected)) else {
        return false;
    };
    if expected.is_empty() || expected.len() > 64 || salt.is_empty() || salt.len() > 64 {
        return false;
    }
    let Ok(actual) = derive(password, &salt, expected.len()) else {
        return false;
    };
    constant_time_eq(&actual, &expected)
}

fn derive(password: &str, salt: &[u8], length: usize) -> Result<Vec<u8>> {
    let params = Params::new(LOG_N, R, P, length)
        .map_err(|error| ServerError::Message(format!("scrypt parameters: {error}")))?;
    let mut output = vec![0u8; length];
    scrypt(password.as_bytes(), salt, &params, &mut output)
        .map_err(|error| ServerError::Message(format!("scrypt: {error}")))?;
    Ok(output)
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    crate::util::hex_decode(text)
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in left.iter().zip(right) {
        difference |= a ^ b;
    }
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_verifies_against_its_own_hash_only() {
        let hash = hash_password("correct horse").unwrap();
        assert!(hash.starts_with("scrypt$"));
        assert!(verify_password("correct horse", &hash));
        assert!(!verify_password("wrong horse", &hash));
    }

    #[test]
    fn every_hash_gets_a_new_salt() {
        let first = hash_password("same").unwrap();
        let second = hash_password("same").unwrap();
        assert_ne!(first, second);
        assert!(verify_password("same", &first));
        assert!(verify_password("same", &second));
    }

    #[test]
    fn malformed_hashes_are_rejected() {
        for stored in [
            "",
            "scrypt",
            "scrypt$",
            "scrypt$00",
            "bcrypt$00$00",
            "scrypt$zz$zz",
        ] {
            assert!(!verify_password("x", stored), "{stored}");
        }
    }
}
