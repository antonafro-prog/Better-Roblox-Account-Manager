//! Authenticated encryption for the local secret store, `.ramvault` fleet
//! backups and `.ramshare` single-account exports.
//!
//! Passphrase envelopes (`.ramvault`, `.ramshare`):
//!
//! ```text
//! magic[4] | version u8 | m_cost u32le | t_cost u32le | p_cost u32le | salt[16] | nonce[12] | ciphertext+tag
//! ```
//!
//! Key envelopes (`secrets.bin`, keyed by the OS-protected master key):
//!
//! ```text
//! "RAMK" | version u8 | nonce[12] | ciphertext+tag
//! ```
//!
//! In both formats the whole header is bound to the ciphertext as AES-GCM
//! associated data, so tampering with KDF parameters or the magic fails
//! decryption instead of silently producing garbage.

use crate::{Error, Result};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::rngs::OsRng;
use rand::RngCore;
use zeroize::Zeroizing;

pub const MAGIC_VAULT: [u8; 4] = *b"RAMV";
pub const MAGIC_SHARE: [u8; 4] = *b"RAMS";
pub const MAGIC_LOCAL: [u8; 4] = *b"RAMK";

const FORMAT_VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const PASS_HEADER_LEN: usize = 4 + 1 + 12 + SALT_LEN + NONCE_LEN;
const KEY_HEADER_LEN: usize = 4 + 1 + NONCE_LEN;
pub const MIN_PASSPHRASE_CHARS: usize = 8;

pub type Key = Zeroizing<[u8; 32]>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl KdfParams {
    /// 64 MiB, 3 passes, 1 lane: OWASP's Argon2id baseline.
    pub const DEFAULT: Self = Self { m_cost_kib: 64 * 1024, t_cost: 3, p_cost: 1 };

    /// Bounds checked before deriving, so a crafted file can't make us
    /// allocate gigabytes or spin forever.
    fn validate(&self) -> Result<()> {
        let ok = self.p_cost >= 1
            && self.p_cost <= 16
            && self.t_cost >= 1
            && self.t_cost <= 10
            && self.m_cost_kib >= 8 * self.p_cost
            && self.m_cost_kib <= 1024 * 1024;
        if ok {
            Ok(())
        } else {
            Err(Error::Crypto("unsupported key-derivation parameters".into()))
        }
    }
}

pub fn random_key() -> Key {
    let mut k = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(k.as_mut());
    k
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    OsRng.fill_bytes(&mut b);
    b
}

/// Hex string of `n` random bytes. 32 bytes = a 256-bit API bearer token.
pub fn random_token_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Constant-time comparison for bearer tokens.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn derive_key(passphrase: &[u8], salt: &[u8], params: KdfParams) -> Result<Key> {
    params.validate()?;
    let p = Params::new(params.m_cost_kib, params.t_cost, params.p_cost, Some(32))
        .map_err(|e| Error::Crypto(format!("argon2 params: {e}")))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, p);
    let mut key = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(passphrase, salt, key.as_mut())
        .map_err(|e| Error::Crypto(format!("argon2: {e}")))?;
    Ok(key)
}

pub fn check_passphrase(passphrase: &str) -> Result<()> {
    if passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(Error::invalid(format!(
            "passphrase must be at least {MIN_PASSPHRASE_CHARS} characters"
        )));
    }
    Ok(())
}

pub fn seal_with_passphrase(
    magic: [u8; 4],
    passphrase: &str,
    plaintext: &[u8],
    params: KdfParams,
) -> Result<Vec<u8>> {
    check_passphrase(passphrase)?;
    params.validate()?;
    let salt: [u8; SALT_LEN] = random_bytes();
    let nonce: [u8; NONCE_LEN] = random_bytes();

    let mut out = Vec::with_capacity(PASS_HEADER_LEN + plaintext.len() + 16);
    out.extend_from_slice(&magic);
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&params.m_cost_kib.to_le_bytes());
    out.extend_from_slice(&params.t_cost.to_le_bytes());
    out.extend_from_slice(&params.p_cost.to_le_bytes());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);

    let key = derive_key(passphrase.as_bytes(), &salt, params)?;
    let cipher = Aes256Gcm::new_from_slice(key.as_ref()).map_err(|e| Error::Crypto(e.to_string()))?;
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: plaintext, aad: &out })
        .map_err(|_| Error::Crypto("encryption failed".into()))?;
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn open_with_passphrase(
    expected_magic: [u8; 4],
    passphrase: &str,
    data: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    if data.len() < PASS_HEADER_LEN + 16 {
        return Err(Error::Crypto("file is too short to be a Mastermind export".into()));
    }
    if data[..4] != expected_magic {
        return Err(Error::Crypto("not the expected file type".into()));
    }
    if data[4] != FORMAT_VERSION {
        return Err(Error::Crypto(format!("unsupported format version {}", data[4])));
    }
    let u32_at = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
    let params = KdfParams { m_cost_kib: u32_at(5), t_cost: u32_at(9), p_cost: u32_at(13) };
    let salt = &data[17..17 + SALT_LEN];
    let nonce = &data[17 + SALT_LEN..PASS_HEADER_LEN];
    let header = &data[..PASS_HEADER_LEN];

    let key = derive_key(passphrase.as_bytes(), salt, params)?;
    let cipher = Aes256Gcm::new_from_slice(key.as_ref()).map_err(|e| Error::Crypto(e.to_string()))?;
    let pt = cipher
        .decrypt(Nonce::from_slice(nonce), Payload { msg: &data[PASS_HEADER_LEN..], aad: header })
        .map_err(|_| Error::Crypto("wrong passphrase or the file is corrupted".into()))?;
    Ok(Zeroizing::new(pt))
}

pub fn seal_with_key(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>> {
    let nonce: [u8; NONCE_LEN] = random_bytes();
    let mut out = Vec::with_capacity(KEY_HEADER_LEN + plaintext.len() + 16);
    out.extend_from_slice(&MAGIC_LOCAL);
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&nonce);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| Error::Crypto(e.to_string()))?;
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: plaintext, aad: &out })
        .map_err(|_| Error::Crypto("encryption failed".into()))?;
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn open_with_key(key: &[u8; 32], data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if data.len() < KEY_HEADER_LEN + 16 || data[..4] != MAGIC_LOCAL {
        return Err(Error::Crypto("secret store is not in the expected format".into()));
    }
    if data[4] != FORMAT_VERSION {
        return Err(Error::Crypto(format!("unsupported secret store version {}", data[4])));
    }
    let header = &data[..KEY_HEADER_LEN];
    let nonce = &data[5..KEY_HEADER_LEN];
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| Error::Crypto(e.to_string()))?;
    let pt = cipher
        .decrypt(Nonce::from_slice(nonce), Payload { msg: &data[KEY_HEADER_LEN..], aad: header })
        .map_err(|_| {
            Error::Crypto("secret store could not be decrypted with this machine's master key".into())
        })?;
    Ok(Zeroizing::new(pt))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Small parameters keep the tests fast; production uses KdfParams::DEFAULT.
    const FAST: KdfParams = KdfParams { m_cost_kib: 256, t_cost: 1, p_cost: 1 };

    #[test]
    fn passphrase_roundtrip() {
        let sealed = seal_with_passphrase(MAGIC_VAULT, "correct horse", b"hello fleet", FAST).unwrap();
        let opened = open_with_passphrase(MAGIC_VAULT, "correct horse", &sealed).unwrap();
        assert_eq!(opened.as_slice(), b"hello fleet");
    }

    #[test]
    fn wrong_passphrase_fails() {
        let sealed = seal_with_passphrase(MAGIC_VAULT, "correct horse", b"x", FAST).unwrap();
        assert!(open_with_passphrase(MAGIC_VAULT, "wrong horse!", &sealed).is_err());
    }

    #[test]
    fn wrong_magic_fails() {
        let sealed = seal_with_passphrase(MAGIC_SHARE, "correct horse", b"x", FAST).unwrap();
        assert!(open_with_passphrase(MAGIC_VAULT, "correct horse", &sealed).is_err());
    }

    #[test]
    fn tampered_header_or_body_fails() {
        let sealed = seal_with_passphrase(MAGIC_VAULT, "correct horse", b"payload", FAST).unwrap();
        // Flip a salt byte: derives a different key.
        let mut a = sealed.clone();
        a[20] ^= 1;
        assert!(open_with_passphrase(MAGIC_VAULT, "correct horse", &a).is_err());
        // Flip a ciphertext byte: tag check fails.
        let mut b = sealed.clone();
        let last = b.len() - 1;
        b[last] ^= 1;
        assert!(open_with_passphrase(MAGIC_VAULT, "correct horse", &b).is_err());
    }

    #[test]
    fn hostile_kdf_params_rejected() {
        let mut sealed = seal_with_passphrase(MAGIC_VAULT, "correct horse", b"x", FAST).unwrap();
        // m_cost = u32::MAX would try to allocate 4 TiB.
        sealed[5..9].copy_from_slice(&u32::MAX.to_le_bytes());
        let err = open_with_passphrase(MAGIC_VAULT, "correct horse", &sealed).unwrap_err();
        assert!(err.to_string().contains("parameters"));
    }

    #[test]
    fn short_passphrase_rejected() {
        assert!(seal_with_passphrase(MAGIC_VAULT, "short", b"x", FAST).is_err());
    }

    #[test]
    fn key_roundtrip_and_wrong_key() {
        let k = random_key();
        let sealed = seal_with_key(&k, b"secret").unwrap();
        assert_eq!(open_with_key(&k, &sealed).unwrap().as_slice(), b"secret");
        let other = random_key();
        assert!(open_with_key(&other, &sealed).is_err());
    }

    #[test]
    fn token_and_ct_eq() {
        let t = random_token_hex(32);
        assert_eq!(t.len(), 64);
        assert!(ct_eq(t.as_bytes(), t.clone().as_bytes()));
        assert!(!ct_eq(t.as_bytes(), b"nope"));
    }
}
