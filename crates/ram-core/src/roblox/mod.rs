pub mod client;
pub mod launch;
pub mod links;

pub use client::{AuthedUser, Moderation, Presence, RobloxClient, Validation};

use crate::{Error, Result};

const COOKIE_NAME: &str = ".ROBLOSECURITY";

/// Accept a cookie as pasted from DevTools, a cookie header or a
/// `.ROBLOSECURITY=...` pair, and return just the value. Rejects anything
/// that could smuggle extra headers.
pub fn normalize_cookie(input: &str) -> Result<String> {
    let mut v = input.trim().trim_matches('"').trim();
    if let Some(idx) = v.find(&format!("{COOKIE_NAME}=")) {
        v = &v[idx + COOKIE_NAME.len() + 1..];
        if let Some(end) = v.find(';') {
            v = &v[..end];
        }
    }
    let v = v.trim();
    if v.len() < 100 {
        return Err(Error::invalid("that doesn't look like a .ROBLOSECURITY cookie (too short)"));
    }
    if v.chars().any(|c| c.is_control() || c == ';' || c == ' ' || !c.is_ascii()) {
        return Err(Error::invalid("cookie contains characters that aren't allowed"));
    }
    Ok(v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake() -> String {
        format!("_|WARNING:-DO-NOT-SHARE-THIS.--Sharing-this-will-allow-someone-to-log-in-as-you.|_{}", "A1".repeat(200))
    }

    #[test]
    fn normalizes_cookie_forms() {
        let c = fake();
        assert_eq!(normalize_cookie(&c).unwrap(), c);
        assert_eq!(normalize_cookie(&format!("  \"{c}\" ")).unwrap(), c);
        assert_eq!(normalize_cookie(&format!(".ROBLOSECURITY={c}; path=/")).unwrap(), c);
        assert_eq!(normalize_cookie(&format!("RBXEventTrackerV2=x; .ROBLOSECURITY={c}")).unwrap(), c);
    }

    #[test]
    fn rejects_bad_cookies() {
        assert!(normalize_cookie("short").is_err());
        assert!(normalize_cookie(&format!("{}\r\nX-Evil: 1", fake())).is_err());
    }
}
