//! Turn whatever the user pastes (place ID, game URL, VIP link, share link,
//! `roblox://` deep link, "placeId jobId") into a launch target.

use super::launch::is_job_id;
use crate::model::LaunchTarget;
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedLink {
    Target(LaunchTarget),
    /// `roblox.com/share?code=...&type=Server` — needs an API call to resolve.
    ShareCode(String),
}

pub fn parse_link(input: &str) -> Result<ParsedLink> {
    let s = input.trim();
    if s.is_empty() {
        return Err(Error::invalid("enter a place ID, game link or private server link"));
    }

    // Bare place ID.
    if let Ok(place_id) = s.parse::<u64>() {
        return Ok(ParsedLink::Target(LaunchTarget::Place { place_id }));
    }

    // "placeId jobId" or "placeId:jobId" or "placeId/jobId".
    let parts: Vec<&str> = s.split(|c: char| c.is_whitespace() || c == ':' || c == '/').filter(|p| !p.is_empty()).collect();
    if parts.len() == 2 {
        if let (Ok(place_id), true) = (parts[0].parse::<u64>(), is_job_id(parts[1])) {
            return Ok(ParsedLink::Target(LaunchTarget::Server { place_id, job_id: parts[1].to_string() }));
        }
    }

    let with_scheme = if s.starts_with("http://") || s.starts_with("https://") || s.starts_with("roblox://") {
        s.to_string()
    } else if s.starts_with("www.") || s.starts_with("roblox.com") {
        format!("https://{s}")
    } else {
        return Err(Error::invalid("couldn't recognise that link"));
    };
    let url = url::Url::parse(&with_scheme).map_err(|_| Error::invalid("couldn't parse that link"))?;

    let query = |name: &str| -> Option<String> {
        url.query_pairs().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.into_owned())
    };

    if url.scheme() == "roblox" {
        // roblox://placeId=123&gameInstanceId=... or roblox://experiences/start?placeId=...
        let raw = with_scheme.trim_start_matches("roblox://");
        let q = raw.split_once('?').map(|(_, q)| q).unwrap_or(raw);
        let pairs: Vec<(String, String)> = url::form_urlencoded::parse(q.as_bytes()).into_owned().collect();
        let get = |n: &str| pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.clone());
        let place_id = get("placeId").and_then(|p| p.parse().ok()).ok_or_else(|| Error::invalid("roblox:// link has no placeId"))?;
        if let Some(job) = get("gameInstanceId").filter(|j| is_job_id(j)) {
            return Ok(ParsedLink::Target(LaunchTarget::Server { place_id, job_id: job }));
        }
        if let Some(code) = get("linkCode") {
            return Ok(ParsedLink::Target(LaunchTarget::Private { place_id, link_code: Some(code), access_code: None }));
        }
        return Ok(ParsedLink::Target(LaunchTarget::Place { place_id }));
    }

    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    if !(host == "roblox.com" || host.ends_with(".roblox.com")) {
        return Err(Error::invalid("only roblox.com links are supported"));
    }
    let segs: Vec<&str> = url.path_segments().map(|s| s.filter(|p| !p.is_empty()).collect()).unwrap_or_default();

    if segs.first().map(|s| s.eq_ignore_ascii_case("share")).unwrap_or(false) {
        let code = query("code").ok_or_else(|| Error::invalid("share link has no code"))?;
        let kind = query("type").unwrap_or_default();
        if !kind.is_empty() && !kind.eq_ignore_ascii_case("server") {
            return Err(Error::invalid("only private server share links can be launched"));
        }
        return Ok(ParsedLink::ShareCode(code));
    }

    // /games/{placeId}/... and /games/start?placeId=...
    let place_from_path = match segs.as_slice() {
        [g, id, ..] if g.eq_ignore_ascii_case("games") => id.parse::<u64>().ok(),
        _ => None,
    };
    let place_id = place_from_path
        .or_else(|| query("placeId").and_then(|p| p.parse().ok()))
        .ok_or_else(|| Error::invalid("couldn't find a place ID in that link"))?;

    if let Some(code) = query("privateServerLinkCode").or_else(|| query("linkCode")) {
        return Ok(ParsedLink::Target(LaunchTarget::Private { place_id, link_code: Some(code), access_code: None }));
    }
    if let Some(code) = query("accessCode") {
        return Ok(ParsedLink::Target(LaunchTarget::Private { place_id, link_code: None, access_code: Some(code) }));
    }
    if let Some(job) = query("gameInstanceId").or_else(|| query("jobId")).filter(|j| is_job_id(j)) {
        return Ok(ParsedLink::Target(LaunchTarget::Server { place_id, job_id: job }));
    }
    Ok(ParsedLink::Target(LaunchTarget::Place { place_id }))
}

#[cfg(test)]
mod tests {
    use super::*;
    const JOB: &str = "1a2b3c4d-1111-2222-3333-444455556666";

    fn target(s: &str) -> LaunchTarget {
        match parse_link(s).unwrap() {
            ParsedLink::Target(t) => t,
            other => panic!("expected target, got {other:?}"),
        }
    }

    #[test]
    fn plain_ids() {
        assert_eq!(target("920587237"), LaunchTarget::Place { place_id: 920587237 });
        assert_eq!(target(&format!("920587237 {JOB}")), LaunchTarget::Server { place_id: 920587237, job_id: JOB.into() });
        assert_eq!(target(&format!("920587237:{JOB}")), LaunchTarget::Server { place_id: 920587237, job_id: JOB.into() });
    }

    #[test]
    fn game_urls() {
        assert_eq!(target("https://www.roblox.com/games/920587237/Adopt-Me"), LaunchTarget::Place { place_id: 920587237 });
        assert_eq!(target("roblox.com/games/920587237"), LaunchTarget::Place { place_id: 920587237 });
        assert_eq!(
            target(&format!("https://www.roblox.com/games/start?placeId=5&gameInstanceId={JOB}")),
            LaunchTarget::Server { place_id: 5, job_id: JOB.into() }
        );
    }

    #[test]
    fn private_links() {
        assert_eq!(
            target("https://www.roblox.com/games/920587237/Adopt-Me?privateServerLinkCode=87654321"),
            LaunchTarget::Private { place_id: 920587237, link_code: Some("87654321".into()), access_code: None }
        );
        assert_eq!(
            parse_link("https://www.roblox.com/share?code=abc123&type=Server").unwrap(),
            ParsedLink::ShareCode("abc123".into())
        );
        assert!(parse_link("https://www.roblox.com/share?code=abc&type=ExperienceDetails").is_err());
    }

    #[test]
    fn deep_links() {
        assert_eq!(target(&format!("roblox://placeId=7&gameInstanceId={JOB}")), LaunchTarget::Server { place_id: 7, job_id: JOB.into() });
        assert_eq!(target("roblox://experiences/start?placeId=7"), LaunchTarget::Place { place_id: 7 });
    }

    #[test]
    fn rejects_other_hosts() {
        assert!(parse_link("https://evil.example/games/1").is_err());
        assert!(parse_link("https://roblox.com.evil.example/games/1").is_err());
        assert!(parse_link("hello").is_err());
    }
}
