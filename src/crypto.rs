//! AES-256-GCM sealing and the two password key derivations: Argon2id for current
//! lockers, scrypt for lockers made by DPLocker 1.x.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub const KEY_LENGTH: usize = 32;
const NONCE_LENGTH: usize = 12;

/// A secret key that is wiped from memory when dropped.
pub type Key = Zeroizing<[u8; KEY_LENGTH]>;

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the system has no secure random numbers");
    bytes
}

pub fn new_key() -> Key {
    Zeroizing::new(random_bytes())
}

pub fn key_from_slice(bytes: &[u8]) -> Option<Key> {
    Some(Zeroizing::new(bytes.try_into().ok()?))
}

/// Encrypts and puts the random 12-byte nonce in front. `context` is not stored but must
/// be the same to decrypt; files and the index use an empty one, as 1.x did.
pub fn seal(key: &Key, plaintext: &[u8], context: &[u8]) -> Vec<u8> {
    let nonce: [u8; NONCE_LENGTH] = random_bytes();
    let sealed = Aes256Gcm::new((&**key).into())
        .encrypt(&Nonce::from(nonce), Payload { msg: plaintext, aad: context })
        .expect("AES-GCM only fails on inputs over 64 GB");
    [&nonce[..], &sealed].concat()
}

/// None means the wrong key, or data that was changed.
pub fn open(key: &Key, data: &[u8], context: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let (nonce, sealed) = data.split_at_checked(NONCE_LENGTH)?;
    let nonce: [u8; NONCE_LENGTH] = nonce.try_into().ok()?;
    Aes256Gcm::new((&**key).into())
        .decrypt(&Nonce::from(nonce), Payload { msg: sealed, aad: context })
        .ok()
        .map(Zeroizing::new)
}

/// How a password becomes a key. Stored with the locker so later versions can raise the
/// cost without breaking older lockers.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Kdf {
    pub name: String,
    #[serde(rename = "memoryKiB")]
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
    pub salt: String,
}

impl Kdf {
    pub fn new() -> Kdf {
        Kdf {
            name: "argon2id".into(),
            memory_kib: 128 * 1024,
            passes: 4,
            lanes: 1,
            salt: hex::encode(random_bytes::<16>()),
        }
    }

    /// Bound into the sealed secrets, so these settings can't be edited unnoticed.
    pub fn context(&self) -> Vec<u8> {
        format!("DPLocker keys v2|{}|{}|{}|{}|{}", self.name, self.memory_kib, self.passes, self.lanes, self.salt).into_bytes()
    }

    pub fn derive(&self, password: &str) -> Option<Key> {
        // A damaged or tampered file must not make the program ask for absurd memory.
        let sane = self.name == "argon2id"
            && (8 * 1024..=1024 * 1024).contains(&self.memory_kib)
            && (1..=16).contains(&self.passes)
            && (1..=8).contains(&self.lanes);
        let salt = hex::decode(&self.salt).ok()?;
        if !sane || salt.len() < 16 {
            return None;
        }
        let params = Params::new(self.memory_kib, self.passes, self.lanes, Some(KEY_LENGTH)).ok()?;
        let mut key = Zeroizing::new([0u8; KEY_LENGTH]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password.as_bytes(), &salt, &mut *key)
            .ok()?;
        Some(key)
    }
}

impl Default for Kdf {
    fn default() -> Self {
        Kdf::new()
    }
}

/// The derivation 1.x used: scrypt with N = 65536, r = 8, p = 1.
pub fn derive_scrypt(password: &str, salt: &[u8]) -> Option<Key> {
    let params = scrypt::Params::new(16, 8, 1).ok()?;
    let mut key = Zeroizing::new([0u8; KEY_LENGTH]);
    scrypt::scrypt(password.as_bytes(), salt, &params, &mut *key).ok()?;
    Some(key)
}
