//! Encryption of synced secrets: a key derived from the sync password with
//! Argon2id, and XChaCha20-Poly1305 to seal the data with it.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use chacha20poly1305::aead::rand_core::RngCore;
use chacha20poly1305::aead::{Aead, KeyInit, OsRng};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};

pub const KEY_LEN: usize = 32;
pub type Key = [u8; KEY_LEN];

/// How the key is derived from the password; stored next to the data so
/// another computer derives the same key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kdf {
    pub algorithm: String,
    /// Base64.
    pub salt: String,
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

impl Kdf {
    /// New parameters with a random salt (64 MiB, 3 passes).
    pub fn new() -> Self {
        Self::with_cost(64 * 1024, 3)
    }

    /// Parameters with a random salt and the given cost (cheap ones in tests).
    pub fn with_cost(memory_kib: u32, iterations: u32) -> Self {
        Self {
            algorithm: "argon2id".into(),
            salt: STANDARD.encode(random::<16>()),
            memory_kib,
            iterations,
            parallelism: 1,
        }
    }

    pub fn derive(&self, password: &str) -> Result<Key, String> {
        if self.algorithm != "argon2id" {
            return Err(format!("unknown key derivation \"{}\"", self.algorithm));
        }
        let salt = STANDARD
            .decode(&self.salt)
            .map_err(|_| "damaged key parameters".to_owned())?;
        let params = Params::new(
            self.memory_kib,
            self.iterations,
            self.parallelism,
            Some(KEY_LEN),
        )
        .map_err(|e| e.to_string())?;
        let mut key = [0; KEY_LEN];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), &salt, &mut key)
            .map_err(|e| e.to_string())?;
        Ok(key)
    }
}

impl Default for Kdf {
    fn default() -> Self {
        Self::new()
    }
}

/// Encrypted data: a random nonce and the ciphertext with its tag (base64).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    pub nonce: String,
    pub data: String,
}

pub fn seal(key: &Key, plain: &[u8]) -> Sealed {
    let cipher = XChaCha20Poly1305::new(key.into());
    let nonce = random::<24>();
    let data = cipher
        .encrypt(XNonce::from_slice(&nonce), plain)
        .expect("encryption of an in-memory buffer");
    Sealed {
        nonce: STANDARD.encode(nonce),
        data: STANDARD.encode(data),
    }
}

/// The plain data, or an error when the key is wrong or the data damaged.
pub fn open(key: &Key, sealed: &Sealed) -> Result<Vec<u8>, String> {
    let bad = || "wrong password, or the data is damaged".to_owned();
    let nonce = STANDARD.decode(&sealed.nonce).map_err(|_| bad())?;
    let data = STANDARD.decode(&sealed.data).map_err(|_| bad())?;
    if nonce.len() != 24 {
        return Err(bad());
    }
    XChaCha20Poly1305::new(key.into())
        .decrypt(XNonce::from_slice(&nonce), data.as_slice())
        .map_err(|_| bad())
}

/// Random bytes from the operating system.
pub fn random<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    OsRng.fill_bytes(&mut out);
    out
}

/// URL-safe base64 without padding (PKCE, `state`).
pub fn base64url(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

pub fn key_from_base64(text: &str) -> Option<Key> {
    STANDARD.decode(text).ok()?.try_into().ok()
}

pub fn key_to_base64(key: &Key) -> String {
    STANDARD.encode(key)
}
