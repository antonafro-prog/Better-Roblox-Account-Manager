//! Builds the `roblox-player:` launch URI that `RobloxPlayerBeta.exe` accepts
//! as its first argument — the same URI the website's Play button produces.

use crate::model::LaunchTarget;
use crate::{Error, Result};
use rand::Rng;

const PLACE_LAUNCHER: &str = "https://www.roblox.com/Game/PlaceLauncher.ashx";

pub fn new_browser_tracker_id() -> u64 {
    rand::thread_rng().gen_range(100_000_000_000..999_999_999_999)
}

pub fn is_job_id(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn is_safe_code(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The PlaceLauncher request for a target, or `None` for "open the app".
pub fn place_launcher_url(target: &LaunchTarget, browser_tracker_id: u64, join_attempt_id: &str) -> Result<Option<String>> {
    let url = match target {
        LaunchTarget::Home => return Ok(None),
        LaunchTarget::Follow { .. } => {
            return Err(Error::invalid("follow targets must be resolved to a server before launch"))
        }
        LaunchTarget::Place { place_id } => format!(
            "{PLACE_LAUNCHER}?request=RequestGame&browserTrackerId={browser_tracker_id}&placeId={place_id}\
             &isPlayTogetherGame=false&joinAttemptId={join_attempt_id}&joinAttemptOrigin=PlayButton"
        ),
        LaunchTarget::Server { place_id, job_id } => {
            if !is_job_id(job_id) {
                return Err(Error::invalid("server JobId must be a UUID"));
            }
            format!(
                "{PLACE_LAUNCHER}?request=RequestGameJob&browserTrackerId={browser_tracker_id}&placeId={place_id}\
                 &gameId={job_id}&isPlayTogetherGame=false&joinAttemptId={join_attempt_id}\
                 &joinAttemptOrigin=publicServerListJoin"
            )
        }
        LaunchTarget::Private { place_id, link_code, access_code } => {
            let mut u = format!(
                "{PLACE_LAUNCHER}?request=RequestPrivateGame&browserTrackerId={browser_tracker_id}&placeId={place_id}"
            );
            match (link_code.as_deref(), access_code.as_deref()) {
                (None, None) => return Err(Error::invalid("private server needs a link code or access code")),
                (link, access) => {
                    if let Some(a) = access {
                        if !is_safe_code(a) {
                            return Err(Error::invalid("access code contains unexpected characters"));
                        }
                        u.push_str(&format!("&accessCode={a}"));
                    }
                    if let Some(l) = link {
                        if !is_safe_code(l) {
                            return Err(Error::invalid("link code contains unexpected characters"));
                        }
                        u.push_str(&format!("&linkCode={l}"));
                    }
                }
            }
            u.push_str(&format!("&joinAttemptId={join_attempt_id}&joinAttemptOrigin=privateServerListJoin"));
            u
        }
    };
    Ok(Some(url))
}

pub fn launch_uri(ticket: &str, target: &LaunchTarget, browser_tracker_id: u64, launch_time_ms: i64) -> Result<String> {
    if ticket.is_empty() || ticket.contains('+') || ticket.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Error::invalid("authentication ticket has an unexpected format"));
    }
    let join_attempt_id = uuid::Uuid::new_v4().to_string();
    let common = format!(
        "+browsertrackerid:{browser_tracker_id}+robloxLocale:en_us+gameLocale:en_us+channel:+LaunchExp:InApp"
    );
    Ok(match place_launcher_url(target, browser_tracker_id, &join_attempt_id)? {
        Some(url) => format!(
            "roblox-player:1+launchmode:play+gameinfo:{ticket}+launchtime:{launch_time_ms}+placelauncherurl:{}{common}",
            urlencoding::encode(&url)
        ),
        None => format!("roblox-player:1+launchmode:app+gameinfo:{ticket}+launchtime:{launch_time_ms}{common}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const JOB: &str = "1a2b3c4d-1111-2222-3333-444455556666";

    #[test]
    fn job_id_validation() {
        assert!(is_job_id(JOB));
        assert!(!is_job_id("1a2b3c4d-1111-2222-3333-44445555666"));
        assert!(!is_job_id("1a2b3c4d+1111-2222-3333-444455556666"));
    }

    #[test]
    fn place_uri_is_well_formed() {
        let uri = launch_uri("TICKET123", &LaunchTarget::Place { place_id: 920587237 }, 123456789012, 1_700_000_000_000).unwrap();
        assert!(uri.starts_with("roblox-player:1+launchmode:play+gameinfo:TICKET123+launchtime:1700000000000+placelauncherurl:"));
        assert!(uri.contains("placeId%3D920587237"));
        assert!(uri.contains("request%3DRequestGame%26"));
        assert!(uri.contains("+browsertrackerid:123456789012+"));
        // The embedded URL must be fully encoded so it can't break the '+' framing.
        let embedded = uri.split("+placelauncherurl:").nth(1).unwrap().split('+').next().unwrap();
        assert!(!embedded.contains('&') && !embedded.contains('?'));
    }

    #[test]
    fn server_and_private_targets() {
        let s = launch_uri("T", &LaunchTarget::Server { place_id: 1, job_id: JOB.into() }, 1, 0).unwrap();
        assert!(s.contains("RequestGameJob") && s.contains(JOB));
        let p = launch_uri(
            "T",
            &LaunchTarget::Private { place_id: 1, link_code: Some("123456789".into()), access_code: None },
            1,
            0,
        )
        .unwrap();
        assert!(p.contains("RequestPrivateGame") && p.contains("linkCode%3D123456789"));
        assert!(launch_uri("T", &LaunchTarget::Private { place_id: 1, link_code: Some("a&b".into()), access_code: None }, 1, 0).is_err());
        assert!(launch_uri("T", &LaunchTarget::Server { place_id: 1, job_id: "x".into() }, 1, 0).is_err());
    }

    #[test]
    fn home_and_bad_ticket() {
        let h = launch_uri("T", &LaunchTarget::Home, 1, 0).unwrap();
        assert!(h.contains("launchmode:app") && !h.contains("placelauncherurl"));
        assert!(launch_uri("T+evil", &LaunchTarget::Home, 1, 0).is_err());
        assert!(launch_uri("T", &LaunchTarget::Follow { leader_account_id: "x".into() }, 1, 0).is_err());
    }
}
