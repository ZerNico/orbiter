//! The account backup file, kept by the user: JSON sealed with a password, PBKDF2-HMAC-SHA256 to
//! a 256-bit key, AES-256-GCM with a 12-byte nonce.
//!
//! What goes in it is the fleet's business (see `Fleet::export_accounts`); this only seals and
//! opens bytes. Nothing here logs.

use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, KeyInit};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::store::{hex, random_bytes};

/// What the file says it is.
const FORMAT: &str = "orbiter-accounts";
/// PBKDF2's recommended 600 000 rounds (fewer in tests, which aren't optimised).
pub const ITERATIONS: u32 = if cfg!(test) { 1_000 } else { 600_000 };
/// A file asking for more is refused (it would hold the server up).
const MAX_ITERATIONS: u32 = 10_000_000;
pub const MIN_PASSWORD: usize = 10;

#[derive(Serialize, Deserialize)]
struct File {
    format: String,
    iterations: u32,
    /// Hex.
    salt: String,
    /// Hex.
    nonce: String,
    /// Hex: the sealed JSON and its tag.
    data: String,
}

#[derive(Debug, PartialEq)]
pub enum OpenError {
    NotABackup,
    WrongPassword,
}

impl OpenError {
    pub fn say(&self) -> &'static str {
        match self {
            Self::NotABackup => "Not an account backup.",
            Self::WrongPassword => "Wrong password.",
        }
    }
}

/// `plain` sealed with `password`: the file's text.
pub fn seal(plain: &[u8], password: &str, iterations: u32) -> String {
    let salt = random_bytes::<16>();
    let nonce = random_bytes::<12>();
    let key = derive_key(password.as_bytes(), &salt, iterations);
    let cipher = Aes256Gcm::new_from_slice(&key).expect("a 256-bit key");
    let data = (cipher.encrypt(&nonce.into(), plain)).expect("AES-GCM seals any length");
    let file = File {
        format: FORMAT.to_owned(),
        iterations,
        salt: hex(&salt),
        nonce: hex(&nonce),
        data: hex(&data),
    };
    serde_json::to_string_pretty(&file).expect("always serializes")
}

/// The bytes a file holds, opened with `password`.
pub fn open(text: &str, password: &str) -> Result<Vec<u8>, OpenError> {
    let file: File = serde_json::from_str(text).map_err(|_| OpenError::NotABackup)?;
    let salt = unhex(&file.salt);
    let nonce: Option<[u8; 12]> = unhex(&file.nonce).and_then(|n| n.try_into().ok());
    let (Some(salt), Some(nonce), Some(data)) = (salt, nonce, unhex(&file.data)) else {
        return Err(OpenError::NotABackup);
    };
    if file.format != FORMAT || file.iterations == 0 || file.iterations > MAX_ITERATIONS {
        return Err(OpenError::NotABackup);
    }
    let key = derive_key(password.as_bytes(), &salt, file.iterations);
    let cipher = Aes256Gcm::new_from_slice(&key).expect("a 256-bit key");
    (cipher.decrypt(&nonce.into(), data.as_slice())).map_err(|_| OpenError::WrongPassword)
}

/// PBKDF2-HMAC-SHA256, one block: SHA-256's 32 bytes are the key.
fn derive_key(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let prf = Hmac::<Sha256>::new_from_slice(password).expect("any key length works");
    let mut mac = prf.clone();
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = mac.finalize().into_bytes().into();
    let mut key = u;
    for _ in 1..iterations {
        let mut mac = prf.clone();
        mac.update(&u);
        u = mac.finalize().into_bytes().into();
        for (k, x) in key.iter_mut().zip(u) {
            *k ^= x;
        }
    }
    key
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_matches_rfc_7914() {
        // RFC 7914 §11: PBKDF2-HMAC-SHA256 ("passwd", "salt", 1); its first 32 bytes.
        assert_eq!(
            hex(&derive_key(b"passwd", b"salt", 1)),
            "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc"
        );
        // ("Password", "NaCl", 80000).
        assert_eq!(
            hex(&derive_key(b"Password", b"NaCl", 80_000)),
            "4ddcd8f60b98be21830cee5ef22701f9641a4418d04c0414aeff08876b34ab56"
        );
    }

    #[test]
    fn sealed_opens_with_its_password_only() {
        let file = seal(b"{\"accounts\":[]}", "correct horse", 10);
        assert!(!file.contains("[]"));
        assert_eq!(open(&file, "correct horse").unwrap(), b"{\"accounts\":[]}");
        assert_eq!(open(&file, "wrong horse!"), Err(OpenError::WrongPassword));
    }

    #[test]
    fn other_files_are_not_backups() {
        assert_eq!(open("{}", "x"), Err(OpenError::NotABackup));
        assert_eq!(open("not json", "x"), Err(OpenError::NotABackup));
        let file = seal(b"x", "pw", 10).replace("orbiter-accounts", "other");
        assert_eq!(open(&file, "pw"), Err(OpenError::NotABackup));
        let file = seal(b"x", "pw", 10).replace("\"iterations\": 10", "\"iterations\": 99999999");
        assert_eq!(open(&file, "pw"), Err(OpenError::NotABackup));
    }
}
