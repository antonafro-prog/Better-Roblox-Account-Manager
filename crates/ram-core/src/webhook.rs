//! Discord webhook notifier with per-topic de-duplication and a global rate
//! limit, so a fleet-wide disconnect produces a handful of messages, not 30.

use crate::{Error, Result};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TOPIC_COOLDOWN: Duration = Duration::from_secs(60);
const GLOBAL_SPACING: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug)]
pub enum Tone {
    Info,
    Good,
    Warn,
    Bad,
}

impl Tone {
    fn color(self) -> u32 {
        match self {
            Tone::Info => 0x5865F2,
            Tone::Good => 0x2ECC71,
            Tone::Warn => 0xF1C40F,
            Tone::Bad => 0xE74C3C,
        }
    }
}

pub fn validate_url(url: &str) -> Result<()> {
    let u = url::Url::parse(url.trim()).map_err(|_| Error::invalid("webhook URL is not a valid URL"))?;
    let host = u.host_str().unwrap_or("");
    let ok_host = matches!(host, "discord.com" | "discordapp.com" | "canary.discord.com" | "ptb.discord.com");
    if u.scheme() != "https" || !ok_host || !u.path().starts_with("/api/webhooks/") {
        return Err(Error::invalid("expected a Discord webhook URL (https://discord.com/api/webhooks/...)"));
    }
    Ok(())
}

pub struct Notifier {
    http: reqwest::Client,
    last_topic: Mutex<HashMap<String, Instant>>,
    last_global: tokio::sync::Mutex<Option<Instant>>,
}

impl Notifier {
    pub fn new() -> Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder().timeout(Duration::from_secs(10)).build()?,
            last_topic: Mutex::new(HashMap::new()),
            last_global: tokio::sync::Mutex::new(None),
        })
    }

    /// Returns `Ok(false)` when suppressed by the per-topic cooldown.
    pub async fn send(&self, url: &str, topic: &str, title: &str, body: &str, tone: Tone) -> Result<bool> {
        {
            let mut map = self.last_topic.lock().map_err(|_| Error::invalid("notifier lock poisoned"))?;
            if let Some(t) = map.get(topic) {
                if t.elapsed() < TOPIC_COOLDOWN {
                    return Ok(false);
                }
            }
            map.insert(topic.to_string(), Instant::now());
        }
        {
            let mut g = self.last_global.lock().await;
            if let Some(t) = *g {
                let since = t.elapsed();
                if since < GLOBAL_SPACING {
                    tokio::time::sleep(GLOBAL_SPACING - since).await;
                }
            }
            *g = Some(Instant::now());
        }
        let payload = json!({
            "username": "Mastermind",
            "embeds": [{
                "title": title.chars().take(250).collect::<String>(),
                "description": body.chars().take(3900).collect::<String>(),
                "color": tone.color(),
                "timestamp": chrono::Utc::now().to_rfc3339(),
            }]
        });
        let resp = self.http.post(url).json(&payload).send().await?;
        if resp.status().as_u16() == 429 {
            return Err(Error::RateLimited(5));
        }
        if !resp.status().is_success() {
            return Err(Error::invalid(format!("Discord returned {}", resp.status())));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_validation() {
        assert!(validate_url("https://discord.com/api/webhooks/123/abc").is_ok());
        assert!(validate_url("https://ptb.discord.com/api/webhooks/123/abc").is_ok());
        assert!(validate_url("http://discord.com/api/webhooks/123/abc").is_err());
        assert!(validate_url("https://discord.com.evil.example/api/webhooks/1/x").is_err());
        assert!(validate_url("https://discord.com/channels/1/2").is_err());
    }
}
