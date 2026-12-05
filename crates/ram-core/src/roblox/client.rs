//! Thin, typed client for the Roblox web APIs Mastermind needs.
//!
//! Every authenticated call sends the account's cookie explicitly; nothing is
//! shared through a cookie jar, so one account's session can never leak into
//! another's request. CSRF tokens are cached per cookie and refreshed
//! automatically when Roblox rotates them (HTTP 403 + `x-csrf-token`).

use crate::model::{AccountStatus, ServerInfo, ServerPage};
use crate::{Error, Result};
use reqwest::header::{HeaderMap, HeaderValue, COOKIE, ORIGIN, REFERER};
use reqwest::{Response, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;
use std::time::Duration;

const USER_AGENT: &str = concat!("Mastermind-RAM/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthedUser {
    pub id: u64,
    pub name: String,
    pub display_name: String,
}

#[derive(Debug, Clone)]
pub enum Moderation {
    Clear,
    Punished { status: AccountStatus, summary: String },
}

#[derive(Debug, Clone)]
pub struct Validation {
    pub user: Option<AuthedUser>,
    pub status: AccountStatus,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Presence {
    pub user_id: u64,
    /// 0 offline, 1 website, 2 in game, 3 Studio, 4 invisible.
    pub user_presence_type: u8,
    pub place_id: Option<u64>,
    pub root_place_id: Option<u64>,
    pub game_id: Option<String>,
    pub last_location: Option<String>,
}

pub struct RobloxClient {
    http: reqwest::Client,
    csrf: Mutex<HashMap<u64, String>>,
}

fn cookie_fingerprint(cookie: &str) -> u64 {
    let mut h = DefaultHasher::new();
    cookie.hash(&mut h);
    h.finish()
}

fn cookie_header(cookie: &str) -> Result<HeaderValue> {
    let mut v = HeaderValue::from_str(&format!(".ROBLOSECURITY={cookie}"))
        .map_err(|_| Error::invalid("cookie contains characters that can't be sent"))?;
    v.set_sensitive(true);
    Ok(v)
}

async fn error_for(resp: Response) -> Error {
    let status = resp.status();
    if status == StatusCode::UNAUTHORIZED {
        return Error::InvalidCookie;
    }
    if status == StatusCode::TOO_MANY_REQUESTS {
        let wait = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(30);
        return Error::RateLimited(wait);
    }
    let body = resp.text().await.unwrap_or_default();
    let message = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| v["errors"][0]["message"].as_str().map(str::to_string))
        .unwrap_or_else(|| body.chars().take(200).collect());
    Error::Roblox { status: status.as_u16(), message }
}

async fn ok_or_error(resp: Response) -> Result<Response> {
    if resp.status().is_success() {
        Ok(resp)
    } else {
        Err(error_for(resp).await)
    }
}

impl RobloxClient {
    pub fn new() -> Result<Self> {
        let mut headers = HeaderMap::new();
        headers.insert("accept", HeaderValue::from_static("application/json"));
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .default_headers(headers)
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .gzip(true)
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()?;
        Ok(Self { http, csrf: Mutex::new(HashMap::new()) })
    }

    fn cached_csrf(&self, cookie: &str) -> Option<String> {
        self.csrf.lock().ok()?.get(&cookie_fingerprint(cookie)).cloned()
    }

    fn store_csrf(&self, cookie: &str, token: &str) {
        if let Ok(mut map) = self.csrf.lock() {
            map.insert(cookie_fingerprint(cookie), token.to_string());
        }
    }

    pub fn forget_csrf(&self, cookie: &str) {
        if let Ok(mut map) = self.csrf.lock() {
            map.remove(&cookie_fingerprint(cookie));
        }
    }

    /// POST with the CSRF dance: send, and if Roblox answers 403 with a fresh
    /// `x-csrf-token`, cache it and retry once.
    async fn post_authed(
        &self,
        cookie: &str,
        url: &str,
        body: &Value,
        extra: &[(&'static str, &str)],
    ) -> Result<Response> {
        let cookie_value = cookie_header(cookie)?;
        for _ in 0..2 {
            let token = self.cached_csrf(cookie);
            let mut req = self
                .http
                .post(url)
                .header(COOKIE, cookie_value.clone())
                .header(REFERER, "https://www.roblox.com/")
                .header(ORIGIN, "https://www.roblox.com")
                .json(body);
            for (k, v) in extra {
                req = req.header(*k, *v);
            }
            if let Some(t) = &token {
                req = req.header("x-csrf-token", t);
            }
            let resp = req.send().await?;
            if resp.status() == StatusCode::FORBIDDEN {
                if let Some(fresh) = resp.headers().get("x-csrf-token").and_then(|v| v.to_str().ok()) {
                    if token.as_deref() != Some(fresh) {
                        self.store_csrf(cookie, fresh);
                        continue;
                    }
                }
            }
            return Ok(resp);
        }
        Err(Error::Roblox { status: 403, message: "CSRF token was rejected twice".into() })
    }

    async fn get_authed(&self, cookie: &str, url: &str) -> Result<Response> {
        Ok(self.http.get(url).header(COOKIE, cookie_header(cookie)?).send().await?)
    }

    /// Warm the CSRF cache for an account before a batch launch.
    pub async fn prewarm_csrf(&self, cookie: &str) -> Result<()> {
        if self.cached_csrf(cookie).is_some() {
            return Ok(());
        }
        let resp = self
            .http
            .post("https://auth.roblox.com/v1/authentication-ticket")
            .header(COOKIE, cookie_header(cookie)?)
            .header(REFERER, "https://www.roblox.com/")
            .json(&json!({}))
            .send()
            .await?;
        match resp.headers().get("x-csrf-token").and_then(|v| v.to_str().ok()) {
            Some(t) => {
                self.store_csrf(cookie, t);
                Ok(())
            }
            None if resp.status() == StatusCode::UNAUTHORIZED => Err(Error::InvalidCookie),
            None => Err(error_for(resp).await),
        }
    }

    pub async fn authenticated_user(&self, cookie: &str) -> Result<AuthedUser> {
        let resp = self.get_authed(cookie, "https://users.roblox.com/v1/users/authenticated").await?;
        Ok(ok_or_error(resp).await?.json().await?)
    }

    /// One-time authentication ticket the Roblox client redeems at launch.
    /// Valid for a short window and a single use.
    pub async fn auth_ticket(&self, cookie: &str) -> Result<String> {
        let resp = self
            .post_authed(cookie, "https://auth.roblox.com/v1/authentication-ticket", &json!({}), &[])
            .await?;
        let resp = ok_or_error(resp).await?;
        resp.headers()
            .get("rbx-authentication-ticket")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| Error::Roblox { status: 200, message: "no authentication ticket in response".into() })
    }

    pub async fn moderation(&self, cookie: &str) -> Result<Moderation> {
        let resp = self.get_authed(cookie, "https://usermoderation.roblox.com/v1/not-approved").await?;
        let v: Value = ok_or_error(resp).await?.json().await?;
        Ok(parse_moderation(&v))
    }

    /// Validate a cookie and check its moderation state in one go.
    pub async fn validate(&self, cookie: &str) -> Result<Validation> {
        let user = match self.authenticated_user(cookie).await {
            Ok(u) => u,
            Err(Error::InvalidCookie) => {
                self.forget_csrf(cookie);
                return Ok(Validation {
                    user: None,
                    status: AccountStatus::Expired,
                    note: Some("Session expired or was signed out. Sign in again to refresh it.".into()),
                });
            }
            Err(e) => return Err(e),
        };
        let (status, note) = match self.moderation(cookie).await {
            Ok(Moderation::Clear) => (AccountStatus::Valid, None),
            Ok(Moderation::Punished { status, summary }) => (status, Some(summary)),
            // The moderation endpoint is best-effort; a valid session is still valid.
            Err(Error::RateLimited(_)) | Err(Error::Roblox { .. }) => (AccountStatus::Valid, None),
            Err(e) => return Err(e),
        };
        Ok(Validation { user: Some(user), status, note })
    }

    pub async fn robux(&self, cookie: &str, user_id: u64) -> Result<i64> {
        let url = format!("https://economy.roblox.com/v1/users/{user_id}/currency");
        let v: Value = ok_or_error(self.get_authed(cookie, &url).await?).await?.json().await?;
        v["robux"].as_i64().ok_or_else(|| Error::Roblox { status: 200, message: "no robux field".into() })
    }

    pub async fn presence(&self, cookie: &str, user_ids: &[u64]) -> Result<Vec<Presence>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Resp {
            user_presences: Vec<Presence>,
        }
        let resp = self
            .post_authed(cookie, "https://presence.roblox.com/v1/presence/users", &json!({ "userIds": user_ids }), &[])
            .await?;
        let r: Resp = ok_or_error(resp).await?.json().await?;
        Ok(r.user_presences)
    }

    pub async fn public_servers(
        &self,
        cookie: Option<&str>,
        place_id: u64,
        cursor: Option<&str>,
        descending: bool,
    ) -> Result<ServerPage> {
        let mut url = url::Url::parse(&format!("https://games.roblox.com/v1/games/{place_id}/servers/Public"))
            .expect("static url");
        url.query_pairs_mut()
            .append_pair("sortOrder", if descending { "Desc" } else { "Asc" })
            .append_pair("excludeFullGames", "true")
            .append_pair("limit", "100");
        if let Some(c) = cursor.filter(|c| !c.is_empty()) {
            url.query_pairs_mut().append_pair("cursor", c);
        }
        let req = self.http.get(url);
        let req = match cookie {
            Some(c) => req.header(COOKIE, cookie_header(c)?),
            None => req,
        };
        let v: Value = ok_or_error(req.send().await?).await?.json().await?;
        Ok(parse_servers(&v))
    }

    /// Resolve a `roblox.com/share?code=...&type=Server` link to a place and link code.
    pub async fn resolve_share_link(&self, cookie: &str, code: &str) -> Result<(u64, String)> {
        let resp = self
            .post_authed(
                cookie,
                "https://apis.roblox.com/sharelinks/v1/resolve-link",
                &json!({ "linkId": code, "linkType": "Server" }),
                &[],
            )
            .await?;
        let v: Value = ok_or_error(resp).await?.json().await?;
        let data = &v["privateServerInviteData"];
        let place = data["placeId"].as_u64();
        let link = data["linkCode"].as_str();
        match (place, link) {
            (Some(p), Some(l)) => Ok((p, l.to_string())),
            _ => Err(Error::invalid("share link did not resolve to a private server (expired or not a server link?)")),
        }
    }
}

pub fn parse_moderation(v: &Value) -> Moderation {
    let Some(obj) = v.as_object() else { return Moderation::Clear };
    if obj.is_empty() {
        return Moderation::Clear;
    }
    let kind = obj.get("punishmentTypeDescription").and_then(Value::as_str).unwrap_or("Moderation hold");
    let message = obj.get("messageToUser").and_then(Value::as_str).unwrap_or("");
    let ends = obj.get("endDate").and_then(Value::as_str);
    let status = if kind.to_ascii_lowercase().contains("warn") { AccountStatus::Warned } else { AccountStatus::Banned };
    let mut summary = kind.to_string();
    if let Some(e) = ends {
        summary.push_str(&format!(" (ends {e})"));
    }
    if !message.is_empty() {
        summary.push_str(&format!(": {}", message.chars().take(200).collect::<String>()));
    }
    Moderation::Punished { status, summary }
}

pub fn parse_servers(v: &Value) -> ServerPage {
    let servers = v["data"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    Some(ServerInfo {
                        id: s["id"].as_str()?.to_string(),
                        playing: s["playing"].as_u64().unwrap_or(0) as u32,
                        max_players: s["maxPlayers"].as_u64().unwrap_or(0) as u32,
                        ping: s["ping"].as_u64().map(|p| p as u32),
                        fps: s["fps"].as_f64().map(|f| f as f32),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    ServerPage { servers, next_cursor: v["nextPageCursor"].as_str().map(str::to_string) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moderation_parsing() {
        assert!(matches!(parse_moderation(&json!({})), Moderation::Clear));
        match parse_moderation(&json!({"punishmentTypeDescription": "Ban 1 Day", "messageToUser": "Spam", "endDate": "2026-12-05"})) {
            Moderation::Punished { status, summary } => {
                assert_eq!(status, AccountStatus::Banned);
                assert!(summary.contains("Ban 1 Day") && summary.contains("Spam"));
            }
            _ => panic!("expected punished"),
        }
        match parse_moderation(&json!({"punishmentTypeDescription": "Warn"})) {
            Moderation::Punished { status, .. } => assert_eq!(status, AccountStatus::Warned),
            _ => panic!("expected warned"),
        }
    }

    #[test]
    fn server_page_parsing() {
        let v = json!({
            "nextPageCursor": "abc",
            "data": [
                {"id": "11111111-2222-3333-4444-555555555555", "maxPlayers": 30, "playing": 12, "fps": 59.9, "ping": 71},
                {"id": "66666666-2222-3333-4444-555555555555", "maxPlayers": 30, "playing": 3},
                {"nope": true}
            ]
        });
        let page = parse_servers(&v);
        assert_eq!(page.servers.len(), 2);
        assert_eq!(page.servers[0].ping, Some(71));
        assert_eq!(page.servers[1].ping, None);
        assert_eq!(page.next_cursor.as_deref(), Some("abc"));
    }
}
