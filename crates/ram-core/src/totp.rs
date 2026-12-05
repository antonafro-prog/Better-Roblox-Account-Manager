//! RFC 6238 TOTP (HMAC-SHA1, 30 s step, 6 digits) — what Roblox's
//! authenticator-app 2-step verification uses.

use crate::model::TotpCode;
use crate::{Error, Result};
use data_encoding::{Encoding, Specification};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use std::sync::OnceLock;
use zeroize::Zeroizing;

pub const PERIOD: u64 = 30;
pub const DIGITS: u32 = 6;

fn base32() -> &'static Encoding {
    static ENC: OnceLock<Encoding> = OnceLock::new();
    ENC.get_or_init(|| {
        let mut spec = Specification::new();
        spec.symbols.push_str("ABCDEFGHIJKLMNOPQRSTUVWXYZ234567");
        // Some authenticator exports carry non-zero trailing bits; accept them.
        spec.check_trailing_bits = false;
        spec.encoding().expect("valid base32 spec")
    })
}

/// Accepts a raw base32 secret (any case, spaces/dashes/padding allowed) or a
/// full `otpauth://totp/...?secret=...` URI. Returns canonical base32.
pub fn normalize_secret(input: &str) -> Result<String> {
    let trimmed = input.trim();
    let raw = if trimmed.to_ascii_lowercase().starts_with("otpauth://") {
        let url = url::Url::parse(trimmed).map_err(|_| Error::invalid("invalid otpauth:// URI"))?;
        url.query_pairs()
            .find(|(k, _)| k.eq_ignore_ascii_case("secret"))
            .map(|(_, v)| v.into_owned())
            .ok_or_else(|| Error::invalid("otpauth:// URI has no secret parameter"))?
    } else {
        trimmed.to_string()
    };
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '=')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.is_empty() {
        return Err(Error::invalid("2FA secret is empty"));
    }
    let decoded = decode(&cleaned)?;
    if decoded.len() < 10 {
        return Err(Error::invalid("2FA secret is too short (need at least 16 base32 characters)"));
    }
    Ok(cleaned)
}

fn decode(cleaned: &str) -> Result<Zeroizing<Vec<u8>>> {
    base32()
        .decode(cleaned.as_bytes())
        .map(Zeroizing::new)
        .map_err(|_| Error::invalid("2FA secret is not valid base32"))
}

/// RFC 4226 HOTP with dynamic truncation.
pub fn hotp(key: &[u8], counter: u64, digits: u32) -> u32 {
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(&counter.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[19] & 0x0f) as usize;
    let bin = ((digest[offset] as u32 & 0x7f) << 24)
        | ((digest[offset + 1] as u32) << 16)
        | ((digest[offset + 2] as u32) << 8)
        | (digest[offset + 3] as u32);
    bin % 10u32.pow(digits)
}

pub fn totp_at(key: &[u8], unix_secs: u64, period: u64, digits: u32) -> u32 {
    hotp(key, unix_secs / period, digits)
}

pub fn generate(secret: &str, unix_secs: u64) -> Result<TotpCode> {
    let canonical = normalize_secret(secret)?;
    let key = decode(&canonical)?;
    let value = totp_at(&key, unix_secs, PERIOD, DIGITS);
    Ok(TotpCode {
        code: format!("{value:0width$}", width = DIGITS as usize),
        remaining_secs: (PERIOD - unix_secs % PERIOD) as u32,
        period: PERIOD as u32,
    })
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_KEY: &[u8] = b"12345678901234567890";

    #[test]
    fn rfc4226_hotp_vectors() {
        let expected = [755224, 287082, 359152, 969429, 338314, 254676, 287922, 162583, 399871, 520489];
        for (counter, want) in expected.iter().enumerate() {
            assert_eq!(hotp(RFC_KEY, counter as u64, 6), *want, "counter {counter}");
        }
    }

    #[test]
    fn rfc6238_sha1_vectors() {
        let cases = [
            (59u64, 94287082u32),
            (1111111109, 7081804),
            (1111111111, 14050471),
            (1234567890, 89005924),
            (2000000000, 69279037),
            (20000000000, 65353130),
        ];
        for (t, want) in cases {
            assert_eq!(totp_at(RFC_KEY, t, 30, 8), want, "t={t}");
        }
    }

    #[test]
    fn generate_from_base32_secret() {
        // base32("12345678901234567890")
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        let code = generate(secret, 59).unwrap();
        assert_eq!(code.code, "287082");
        assert_eq!(code.remaining_secs, 1);
        // Same secret, messy formatting.
        let messy = "gezd gnbv gy3t qojq-gezd gnbv gy3t qojq";
        assert_eq!(generate(messy, 59).unwrap().code, "287082");
    }

    #[test]
    fn otpauth_uri_is_accepted() {
        let uri = "otpauth://totp/Roblox:alt1?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Roblox";
        assert_eq!(normalize_secret(uri).unwrap(), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
    }

    #[test]
    fn bad_secrets_rejected() {
        assert!(normalize_secret("").is_err());
        assert!(normalize_secret("not base32 !!").is_err());
        assert!(normalize_secret("GEZDG").is_err());
    }

    #[test]
    fn codes_keep_leading_zeros() {
        // 1111111109 -> 07081804 in 8 digits -> 081804 in 6.
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(generate(secret, 1111111109).unwrap().code, "081804");
    }
}
