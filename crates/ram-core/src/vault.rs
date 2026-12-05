//! Encrypted secret store.
//!
//! Cookies, 2FA seeds and webhook URLs are kept in `secrets.bin`, sealed with
//! AES-256-GCM under a random 256-bit master key. The master key itself is
//! held by the OS: Windows Credential Manager, macOS Keychain or Linux Secret
//! Service in installed mode, or a DPAPI-protected file in portable mode.
//!
//! Storing the master key (not each cookie) in the OS store sidesteps the
//! 2.5 KB Credential Manager blob limit, which current `.ROBLOSECURITY`
//! cookies can exceed.

use crate::crypto::{self, Key};
use crate::paths::AppPaths;
use crate::{store, Error, Result};
use base64::Engine;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const KEYRING_SERVICE: &str = "Mastermind-RAM";
const KEYRING_USER: &str = "vault-master-key";

pub trait KeyProvider: Send + Sync {
    fn load_or_create(&self) -> Result<Key>;
    fn describe(&self) -> &'static str;
}

pub fn provider_for(paths: &AppPaths) -> Box<dyn KeyProvider> {
    if paths.portable {
        Box::new(DpapiFileProvider { path: paths.portable_key_file() })
    } else {
        Box::new(OsKeyringProvider { service: KEYRING_SERVICE.into(), user: KEYRING_USER.into() })
    }
}

fn decode_key(b64: &str) -> Result<Key> {
    let raw = Zeroizing::new(
        base64::engine::general_purpose::STANDARD
            .decode(b64.trim())
            .map_err(|_| Error::Keyring("stored master key is not valid base64".into()))?,
    );
    if raw.len() != 32 {
        return Err(Error::Keyring("stored master key has the wrong length".into()));
    }
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&raw);
    Ok(key)
}

pub struct OsKeyringProvider {
    pub service: String,
    pub user: String,
}

impl KeyProvider for OsKeyringProvider {
    fn load_or_create(&self) -> Result<Key> {
        let entry = keyring::Entry::new(&self.service, &self.user).map_err(|e| Error::Keyring(e.to_string()))?;
        match entry.get_password() {
            Ok(b64) => decode_key(&Zeroizing::new(b64)),
            Err(keyring::Error::NoEntry) => {
                let key = crypto::random_key();
                let b64 = Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(key.as_ref()));
                entry.set_password(&b64).map_err(|e| Error::Keyring(e.to_string()))?;
                Ok(key)
            }
            Err(e) => Err(Error::Keyring(e.to_string())),
        }
    }
    fn describe(&self) -> &'static str {
        if cfg!(windows) {
            "Windows Credential Manager"
        } else if cfg!(target_os = "macos") {
            "macOS Keychain"
        } else {
            "Secret Service"
        }
    }
}

/// Portable mode: the master key is wrapped with DPAPI (`CryptProtectData`),
/// so the data folder can be moved between folders/USB drives but only the
/// same Windows user can unlock it.
pub struct DpapiFileProvider {
    pub path: PathBuf,
}

impl KeyProvider for DpapiFileProvider {
    fn load_or_create(&self) -> Result<Key> {
        match std::fs::read(&self.path) {
            Ok(blob) => {
                let raw = dpapi::unprotect(&blob)?;
                if raw.len() != 32 {
                    return Err(Error::Keyring("portable master key has the wrong length".into()));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw);
                Ok(key)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let key = crypto::random_key();
                let blob = dpapi::protect(key.as_ref())?;
                store::write_bytes_atomic(&self.path, &blob)?;
                Ok(key)
            }
            Err(e) => Err(e.into()),
        }
    }
    fn describe(&self) -> &'static str {
        "DPAPI (portable)"
    }
}

/// For tests.
pub struct StaticKeyProvider(pub [u8; 32]);

impl KeyProvider for StaticKeyProvider {
    fn load_or_create(&self) -> Result<Key> {
        Ok(Zeroizing::new(self.0))
    }
    fn describe(&self) -> &'static str {
        "static (test)"
    }
}

#[cfg(windows)]
mod dpapi {
    use crate::{Error, Result};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use zeroize::Zeroizing;

    pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
        unsafe {
            let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
            let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
            let ok = CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            );
            if ok == 0 {
                return Err(Error::Keyring("CryptProtectData failed".into()));
            }
            let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as _);
            Ok(bytes)
        }
    }

    pub fn unprotect(data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        unsafe {
            let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
            let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
            let ok = CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            );
            if ok == 0 {
                return Err(Error::Keyring(
                    "CryptUnprotectData failed (was this data folder created by another Windows user?)".into(),
                ));
            }
            let slice = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
            let bytes = Zeroizing::new(slice.to_vec());
            zeroize::Zeroize::zeroize(slice);
            LocalFree(out.pbData as _);
            Ok(bytes)
        }
    }
}

#[cfg(not(windows))]
mod dpapi {
    use crate::{Error, Result};
    use zeroize::Zeroizing;
    pub fn protect(_data: &[u8]) -> Result<Vec<u8>> {
        Err(Error::Unsupported("portable mode needs Windows DPAPI"))
    }
    pub fn unprotect(_data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        Err(Error::Unsupported("portable mode needs Windows DPAPI"))
    }
}

pub fn cookie_key(account_id: &str) -> String {
    format!("account:{account_id}:cookie")
}
pub fn totp_key(account_id: &str) -> String {
    format!("account:{account_id}:totp")
}
pub const WEBHOOK_KEY: &str = "webhook:url";

pub struct SecretStore {
    path: PathBuf,
    key: Key,
    entries: BTreeMap<String, Zeroizing<String>>,
    pub backend: &'static str,
}

impl SecretStore {
    pub fn open(path: &Path, provider: &dyn KeyProvider) -> Result<Self> {
        let key = provider.load_or_create()?;
        let entries = match std::fs::read(path) {
            Ok(blob) => {
                let plain = crypto::open_with_key(&key, &blob)?;
                let map: BTreeMap<String, String> = serde_json::from_slice(&plain)?;
                map.into_iter().map(|(k, v)| (k, Zeroizing::new(v))).collect()
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self { path: path.to_path_buf(), key, entries, backend: provider.describe() })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(|v| v.as_str())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        self.entries.insert(key.to_string(), Zeroizing::new(value.to_string()));
        self.persist()
    }

    pub fn remove(&mut self, key: &str) -> Result<()> {
        if self.entries.remove(key).is_some() {
            self.persist()?;
        }
        Ok(())
    }

    /// Remove every secret that belongs to an account.
    pub fn remove_account(&mut self, account_id: &str) -> Result<()> {
        let prefix = format!("account:{account_id}:");
        let before = self.entries.len();
        self.entries.retain(|k, _| !k.starts_with(&prefix));
        if self.entries.len() != before {
            self.persist()?;
        }
        Ok(())
    }

    /// Snapshot of every entry, for `.ramvault` export.
    pub fn export_all(&self) -> BTreeMap<String, String> {
        self.entries.iter().map(|(k, v)| (k.clone(), v.to_string())).collect()
    }

    pub fn set_many(&mut self, items: impl IntoIterator<Item = (String, String)>) -> Result<()> {
        for (k, v) in items {
            self.entries.insert(k, Zeroizing::new(v));
        }
        self.persist()
    }

    fn persist(&self) -> Result<()> {
        let plain: BTreeMap<&str, &str> = self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let json = Zeroizing::new(serde_json::to_vec(&plain)?);
        let sealed = crypto::seal_with_key(&self.key, &json)?;
        store::write_bytes_atomic(&self.path, &sealed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_persist_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.bin");
        let provider = StaticKeyProvider([7u8; 32]);
        {
            let mut s = SecretStore::open(&path, &provider).unwrap();
            s.set(&cookie_key("a1"), "_|WARNING:-DO-NOT-SHARE-THIS.--cookie-value").unwrap();
            s.set(&totp_key("a1"), "GEZDGNBVGY3TQOJQ").unwrap();
            s.set(WEBHOOK_KEY, "https://discord.com/api/webhooks/1/x").unwrap();
        }
        let raw = std::fs::read(&path).unwrap();
        let needle = b"DO-NOT-SHARE";
        assert!(!raw.windows(needle.len()).any(|w| w == needle), "cookie must not be stored in plaintext");

        let mut s = SecretStore::open(&path, &provider).unwrap();
        assert_eq!(s.get(&totp_key("a1")), Some("GEZDGNBVGY3TQOJQ"));
        s.remove_account("a1").unwrap();
        assert!(s.get(&cookie_key("a1")).is_none());
        assert!(s.get(WEBHOOK_KEY).is_some());

        let wrong = StaticKeyProvider([8u8; 32]);
        assert!(SecretStore::open(&path, &wrong).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let blob = dpapi::protect(b"master-key-material").unwrap();
        assert_eq!(dpapi::unprotect(&blob).unwrap().as_slice(), b"master-key-material");
    }
}
