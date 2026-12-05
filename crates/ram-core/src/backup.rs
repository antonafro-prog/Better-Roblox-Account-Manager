//! `.ramvault` (whole fleet) and `.ramshare` (one account) encrypted exports.

use crate::crypto::{self, KdfParams, MAGIC_SHARE, MAGIC_VAULT};
use crate::model::{Account, Schedule, Settings};
use crate::{Error, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

const PAYLOAD_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultPayload {
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    pub accounts: Vec<Account>,
    pub secrets: BTreeMap<String, String>,
    pub settings: Option<Settings>,
    pub schedules: Vec<Schedule>,
}

impl Drop for VaultPayload {
    fn drop(&mut self) {
        for v in self.secrets.values_mut() {
            zeroize::Zeroize::zeroize(v);
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharePayload {
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
    pub account: Account,
    pub cookie: String,
    pub totp_secret: Option<String>,
}

impl Drop for SharePayload {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.cookie);
        if let Some(t) = self.totp_secret.as_mut() {
            zeroize::Zeroize::zeroize(t);
        }
    }
}

pub fn seal_vault(payload: &VaultPayload, passphrase: &str, params: KdfParams) -> Result<Vec<u8>> {
    let json = Zeroizing::new(serde_json::to_vec(payload)?);
    crypto::seal_with_passphrase(MAGIC_VAULT, passphrase, &json, params)
}

pub fn open_vault(data: &[u8], passphrase: &str) -> Result<VaultPayload> {
    let plain = crypto::open_with_passphrase(MAGIC_VAULT, passphrase, data)?;
    let payload: VaultPayload = serde_json::from_slice(&plain)?;
    if payload.version > PAYLOAD_VERSION {
        return Err(Error::invalid("this backup was made by a newer version of Mastermind"));
    }
    Ok(payload)
}

pub fn new_vault_payload(
    accounts: Vec<Account>,
    secrets: BTreeMap<String, String>,
    settings: Settings,
    schedules: Vec<Schedule>,
) -> VaultPayload {
    VaultPayload {
        version: PAYLOAD_VERSION,
        exported_at: Utc::now(),
        accounts,
        secrets,
        settings: Some(settings),
        schedules,
    }
}

pub fn seal_share(
    account: Account,
    cookie: String,
    totp_secret: Option<String>,
    expires_at: Option<DateTime<Utc>>,
    passphrase: &str,
    params: KdfParams,
) -> Result<Vec<u8>> {
    let payload = SharePayload {
        version: PAYLOAD_VERSION,
        exported_at: Utc::now(),
        expires_at,
        account,
        cookie,
        totp_secret,
    };
    let json = Zeroizing::new(serde_json::to_vec(&payload)?);
    crypto::seal_with_passphrase(MAGIC_SHARE, passphrase, &json, params)
}

pub fn open_share(data: &[u8], passphrase: &str, now: DateTime<Utc>) -> Result<SharePayload> {
    let plain = crypto::open_with_passphrase(MAGIC_SHARE, passphrase, data)?;
    let payload: SharePayload = serde_json::from_slice(&plain)?;
    if payload.version > PAYLOAD_VERSION {
        return Err(Error::invalid("this share was made by a newer version of Mastermind"));
    }
    if let Some(exp) = payload.expires_at {
        if now >= exp {
            return Err(Error::invalid(format!("this .ramshare expired on {}", exp.format("%Y-%m-%d %H:%M UTC"))));
        }
    }
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    const FAST: KdfParams = KdfParams { m_cost_kib: 256, t_cost: 1, p_cost: 1 };

    #[test]
    fn vault_roundtrip() {
        let mut secrets = BTreeMap::new();
        secrets.insert("account:a:cookie".to_string(), "c".to_string());
        let acct = Account { id: "a".into(), username: "alt".into(), ..Default::default() };
        let p = new_vault_payload(vec![acct], secrets, Settings::default(), vec![]);
        let sealed = seal_vault(&p, "passphrase1", FAST).unwrap();
        let back = open_vault(&sealed, "passphrase1").unwrap();
        assert_eq!(back.accounts[0].username, "alt");
        assert_eq!(back.secrets["account:a:cookie"], "c");
        // A vault file is not accepted as a share and vice versa.
        assert!(open_share(&sealed, "passphrase1", Utc::now()).is_err());
    }

    #[test]
    fn share_expiry_enforced() {
        let acct = Account { id: "a".into(), username: "alt".into(), ..Default::default() };
        let exp = Utc::now() + chrono::Duration::hours(1);
        let sealed = seal_share(acct, "cookie".into(), None, Some(exp), "passphrase1", FAST).unwrap();
        assert!(open_share(&sealed, "passphrase1", Utc::now()).is_ok());
        let later = Utc::now() + chrono::Duration::hours(2);
        let err = open_share(&sealed, "passphrase1", later).err().expect("expired share must be refused");
        assert!(err.to_string().contains("expired"));
    }
}
